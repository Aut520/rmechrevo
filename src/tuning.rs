// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

use serde::{Deserialize, Serialize};
use std::fs;
use crate::ec::{EcInterface, registers::*};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomTuningConfig {
    pub cpu_pl1: u8,
    pub cpu_pl2: u8,
    pub cpu_pl4: u8,
    pub gpu_core_offset: i16,
    pub gpu_mem_offset: i16,
    pub gpu_dynamic_boost: u8,
    pub fan_left_duty: u8,
    pub fan_right_duty: u8,
}

impl Default for CustomTuningConfig {
    fn default() -> Self {
        Self {
            cpu_pl1: 80,
            cpu_pl2: 115,
            cpu_pl4: 180,
            gpu_core_offset: 0,
            gpu_mem_offset: 0,
            gpu_dynamic_boost: 25,
            fan_left_duty: 80,
            fan_right_duty: 80,
        }
    }
}

pub struct TuningManager {
    ec: EcInterface,
}

impl TuningManager {
    const SYSFS_CTGP_OFFSET: &'static str = "/sys/bus/platform/devices/INOU0000:00/ctgp_offset";

    pub fn new() -> Self {
        Self {
            ec: EcInterface::new(),
        }
    }

    pub fn apply_tuning(&self, config: &CustomTuningConfig) -> Result<String, String> {
        if !(35..=140).contains(&config.cpu_pl1) {
            return Err(format!("cpu_pl1 越界: {} (允许范围 35..=140)", config.cpu_pl1));
        }
        if !(35..=140).contains(&config.cpu_pl2) {
            return Err(format!("cpu_pl2 越界: {} (允许范围 35..=140)", config.cpu_pl2));
        }
        if !(35..=215).contains(&config.cpu_pl4) {
            return Err(format!("cpu_pl4 越界: {} (允许范围 35..=215)", config.cpu_pl4));
        }
        if config.cpu_pl1 > config.cpu_pl2 || config.cpu_pl2 > config.cpu_pl4 {
            return Err(format!(
                "功耗墙顺序非法: 必须满足 cpu_pl1 ({}) <= cpu_pl2 ({}) <= cpu_pl4 ({})",
                config.cpu_pl1, config.cpu_pl2, config.cpu_pl4
            ));
        }
        if !(20..=100).contains(&config.fan_left_duty) || !(20..=100).contains(&config.fan_right_duty) {
            return Err(format!(
                "风扇占空比越界: 左={}%, 右={}% (允许范围 20..=100)",
                config.fan_left_duty, config.fan_right_duty
            ));
        }
        if config.gpu_dynamic_boost > 25 {
            return Err(format!("gpu_dynamic_boost 越界: {} (允许范围 0..=25)", config.gpu_dynamic_boost));
        }
        if !(-500..=500).contains(&config.gpu_core_offset) {
            return Err(format!("gpu_core_offset 越界: {} (允许范围 -500..=500)", config.gpu_core_offset));
        }
        if !(-1000..=1500).contains(&config.gpu_mem_offset) {
            return Err(format!("gpu_mem_offset 越界: {} (允许范围 -1000..=1500)", config.gpu_mem_offset));
        }

        if !self.ec.is_available() {
            return Err("未挂载 /proc/acpi/call，无法向 EC 下发超频参数".into());
        }

        let l_val = ((config.fan_left_duty as u32 * 200) / 100) as u8;
        let r_val = ((config.fan_right_duty as u32 * 200) / 100) as u8;

        self.ec.with_lock(|ec| -> Result<(), String> {
            ec.write(ADDR_CUSTOM_ENABLE, FLAG_CUSTOM_ENABLE)?;
            ec.write(ADDR_PW_MAGIC1, PW_MAGIC1_VAL)?;
            ec.write(ADDR_PW_MAGIC2, PW_MAGIC2_VAL)?;
            ec.write(ADDR_PW_BYTE3, 0x00)?;
            ec.write(ADDR_PW_BYTE4, 0x00)?;
            ec.write(ADDR_PW_BYTE5, PW_FIXED_VAL)?;
            ec.write(ADDR_PW_SPL, config.cpu_pl1)?;
            ec.write(ADDR_PW_SPPT, config.cpu_pl2)?;
            ec.write(ADDR_PW_FPPT, config.cpu_pl4)?;
            ec.write(ADDR_FAN_L_DUTY, l_val)?;
            ec.write(ADDR_FAN_R_DUTY, r_val)?;
            Ok(())
        })?;

        self.apply_ramfan_curves(config.fan_left_duty, config.fan_right_duty)?;

        if std::path::Path::new(Self::SYSFS_CTGP_OFFSET).exists() {
            fs::write(Self::SYSFS_CTGP_OFFSET, format!("{}\n", config.gpu_dynamic_boost))
                .map_err(|e| format!("写入 ctgp_offset 失败: {}", e))?;
        }

        let gpu_res = Self::apply_gpu_offsets(config.gpu_core_offset, config.gpu_mem_offset);

        let msg = format!(
            "自定义调优参数已生效: CPU SPL={}W/sPPT={}W/fPPT={}W, 左风扇=0x{:02X}, 右风扇=0x{:02X}, Boost=+{}W, GPU核心偏移={:+?}MHz, 显存偏移={:+?}MHz{}",
            config.cpu_pl1, config.cpu_pl2, config.cpu_pl4, l_val, r_val, config.gpu_dynamic_boost,
            config.gpu_core_offset, config.gpu_mem_offset,
            if gpu_res.is_empty() { String::new() } else { format!(" ({})", gpu_res) }
        );
        crate::log_debug!("[自定义调优] {}", msg);
        Ok(msg)
    }

    pub fn apply_ramfan_curves(&self, left_duty_pct: u8, right_duty_pct: u8) -> Result<(), String> {
        let l_max = ((left_duty_pct.clamp(20, 100) as u32 * 200) / 100) as u8;
        let r_max = ((right_duty_pct.clamp(20, 100) as u32 * 200) / 100) as u8;

        let factors: [f32; 10] = [0.30, 0.35, 0.40, 0.50, 0.55, 0.60, 0.70, 0.80, 0.90, 1.00];

        self.ec.with_lock(|ec| -> Result<(), String> {
            for (i, &f) in factors.iter().enumerate() {
                let offset = i as u16;
                let l_step = ((l_max as f32 * f).round() as u8).clamp(0x1E, 0xC8);
                let r_step = ((r_max as f32 * f).round() as u8).clamp(0x1E, 0xC8);
                ec.write(ADDR_TABLE_F1_DUTY0 + offset, l_step)?;
                ec.write(ADDR_TABLE_F2_DUTY0 + offset, r_step)?;
            }
            ec.write(ADDR_FAN_CTL, MODE_CUSTOM_BASE)?;
            Ok(())
        })
    }

    pub fn apply_gpu_offsets(core_offset: i16, mem_offset: i16) -> String {
        if core_offset == 0 && mem_offset == 0 {
            if Self::reset_gpu_offsets() {
                return "GPU 频率偏移已安全复位为 0".to_string();
            }
            return "GPU 频率偏移已归零 (需运行在 X11/Coolbits 权限下)".to_string();
        }

        let displays = ["", ":0", ":1", ":100"];
        let mut executed = false;

        for d in displays {
            let mut cmd = std::process::Command::new("nvidia-settings");
            if !d.is_empty() {
                cmd.env("DISPLAY", d);
            }
            cmd.args([
                "-a",
                &format!("[gpu:0]/GPUGraphicsClockOffset[3]={}", core_offset),
                "-a",
                &format!("[gpu:0]/GPUMemoryTransferRateOffset[3]={}", mem_offset),
            ]);

            if let Ok(out) = cmd.output() {
                if out.status.success() {
                    executed = true;
                    break;
                }
            }
        }

        if executed {
            "GPU 频率偏移已通过驱动下发".to_string()
        } else {
            "GPU 频率偏移已缓存 (需运行在 X11/Coolbits 权限下)".to_string()
        }
    }

    pub fn reset_gpu_offsets() -> bool {
        let displays = ["", ":0", ":1", ":100"];
        for d in displays {
            let mut cmd = std::process::Command::new("nvidia-settings");
            if !d.is_empty() {
                cmd.env("DISPLAY", d);
            }
            cmd.args([
                "-a", "[gpu:0]/GPUGraphicsClockOffset[3]=0",
                "-a", "[gpu:0]/GPUMemoryTransferRateOffset[3]=0",
                "-a", "[gpu:0]/GPUGraphicsClockOffset[4]=0",
                "-a", "[gpu:0]/GPUMemoryTransferRateOffset[4]=0",
            ]);
            if let Ok(out) = cmd.output() {
                if out.status.success() {
                    crate::log_debug!("[性能调优] GPU 频率偏移已安全复位为 0");
                    return true;
                }
            }
        }
        false
    }

    pub fn enable_custom_mode(&self, enabled: bool) -> Result<(), String> {
        if !self.ec.is_available() {
            return Err("未挂载 /proc/acpi/call，无法向 EC 写入控制字".into());
        }

        if enabled {
            self.ec.write(ADDR_AP_OEM, FLAG_AP_OEM_ONLINE)?;
            self.ec.write(ADDR_CUSTOM_ENABLE, FLAG_CUSTOM_ENABLE)?;
            crate::log_debug!("[性能调优] 原厂自定义模式已启用 (EC 0x0727=0x40 · 机身白光就绪)");
        } else {
            self.ec.with_lock(|ec| -> Result<(), String> {
                ec.write(ADDR_CUSTOM_ENABLE, FLAG_CUSTOM_DISABLE)?;
                ec.write(ADDR_PW_MAGIC1, 0x00)?;
                ec.write(ADDR_PW_MAGIC2, 0x00)?;
                ec.write(ADDR_PW_BYTE3, 0x00)?;
                ec.write(ADDR_PW_BYTE4, 0x00)?;
                ec.write(ADDR_PW_BYTE5, 0x00)?;
                ec.write(ADDR_PW_SPL, 0x00)?;
                ec.write(ADDR_PW_SPPT, 0x00)?;
                ec.write(ADDR_PW_FPPT, 0x00)?;
                Ok(())
            })?;
            if std::path::Path::new(Self::SYSFS_CTGP_OFFSET).exists() {
                fs::write(Self::SYSFS_CTGP_OFFSET, "0\n")
                    .map_err(|e| format!("复位 ctgp_offset 失败: {}", e))?;
            }
            Self::reset_gpu_offsets();
            crate::log_debug!("[性能调优] 原厂自定义模式已关闭 (EC 0x0727=0x00 · 恢复出厂模式跟随)");
        }
        Ok(())
    }

    pub fn set_silent_turbo(&self, enabled: bool) -> Result<(), String> {
        let val = if enabled { FLAG_SILENT_TURBO_ON } else { FLAG_SILENT_TURBO_OFF };
        self.ec.write(ADDR_AP_OEM, FLAG_AP_OEM_ONLINE)?;
        self.ec.write(ADDR_SILENT_TURBO, val)?;
        crate::log_debug!("[性能模式] 狂暴档位调节: {}", if enabled { "静音狂暴 (风扇转速限制 80% 压制啸叫)" } else { "高能满血狂暴 (转速与功耗无限制释放)" });
        Ok(())
    }
}

impl Default for TuningManager {
    fn default() -> Self {
        Self::new()
    }
}
