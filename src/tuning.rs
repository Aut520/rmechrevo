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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fan_left_curve: Option<[u8; 10]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fan_right_curve: Option<[u8; 10]>,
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
            fan_left_curve: None,
            fan_right_curve: None,
        }
    }
}

// 曲线沿用 EC 的 0.5% 单位，末阶与面板上限一致。
fn fan_steps(duty: u8, curve: Option<[u8; 10]>) -> Result<[u8; 10], String> {
    if !(20..=100).contains(&duty) {
        return Err("风扇上限应为 20% 到 100%".into());
    }
    let maximum = duty * 2;
    if let Some(steps) = curve {
        if steps[0] < 30 || steps[9] != maximum || steps.windows(2).any(|pair| pair[0] > pair[1]) {
            return Err("风扇曲线应从至少 15% 逐级递增，末阶等于风扇上限".into());
        }
        return Ok(steps);
    }
    let factors = [30u16, 35, 40, 50, 55, 60, 70, 80, 90, 100];
    Ok(factors.map(|factor| (((maximum as u16 * factor + 50) / 100) as u8).max(30)))
}

impl CustomTuningConfig {
    pub fn validate(&self) -> Result<(), String> {
        self.fan_tables()?;
        if !(35..=140).contains(&self.cpu_pl1) {
            return Err(format!("cpu_pl1 越界: {} (允许范围 35..=140)", self.cpu_pl1));
        }
        if !(35..=140).contains(&self.cpu_pl2) {
            return Err(format!("cpu_pl2 越界: {} (允许范围 35..=140)", self.cpu_pl2));
        }
        if !(35..=215).contains(&self.cpu_pl4) {
            return Err(format!("cpu_pl4 越界: {} (允许范围 35..=215)", self.cpu_pl4));
        }
        if self.cpu_pl1 > self.cpu_pl2 || self.cpu_pl2 > self.cpu_pl4 {
            return Err(format!(
                "功耗墙顺序非法: 必须满足 cpu_pl1 ({}) <= cpu_pl2 ({}) <= cpu_pl4 ({})",
                self.cpu_pl1, self.cpu_pl2, self.cpu_pl4
            ));
        }
        if !(20..=100).contains(&self.fan_left_duty) || !(20..=100).contains(&self.fan_right_duty) {
            return Err(format!(
                "风扇占空比越界: 左={}%, 右={}% (允许范围 20..=100)",
                self.fan_left_duty, self.fan_right_duty
            ));
        }
        if self.gpu_dynamic_boost > 25 {
            return Err(format!("gpu_dynamic_boost 越界: {} (允许范围 0..=25)", self.gpu_dynamic_boost));
        }
        if !(-500..=500).contains(&self.gpu_core_offset) {
            return Err(format!("gpu_core_offset 越界: {} (允许范围 -500..=500)", self.gpu_core_offset));
        }
        if !(-1000..=1500).contains(&self.gpu_mem_offset) {
            return Err(format!("gpu_mem_offset 越界: {} (允许范围 -1000..=1500)", self.gpu_mem_offset));
        }

        Ok(())
    }

    pub fn fan_tables(&self) -> Result<[[u8; 10]; 2], String> {
        Ok([
            fan_steps(self.fan_left_duty, self.fan_left_curve)?,
            fan_steps(self.fan_right_duty, self.fan_right_curve)?,
        ])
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
        let [left, right] = config.fan_tables()?;
        config.validate()?;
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

        self.write_fan_tables(&left, &right)?;

        let boost_available = std::path::Path::new(Self::SYSFS_CTGP_OFFSET).exists();
        if boost_available {
            fs::write(Self::SYSFS_CTGP_OFFSET, format!("{}\n", config.gpu_dynamic_boost))
                .map_err(|e| format!("写入 ctgp_offset 失败: {}", e))?;
        }

        let mut gpu_res = Self::apply_gpu_offsets(config.gpu_core_offset, config.gpu_mem_offset);
        if !boost_available {
            gpu_res.push_str("，Dynamic Boost 接口不可用，设置仅保存");
        }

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
        let left = fan_steps(left_duty_pct.clamp(20, 100), None)?;
        let right = fan_steps(right_duty_pct.clamp(20, 100), None)?;
        self.write_fan_tables(&left, &right)
    }

    fn write_fan_tables(&self, left: &[u8; 10], right: &[u8; 10]) -> Result<(), String> {
        self.ec.with_lock(|ec| -> Result<(), String> {
            for (i, (&l_step, &r_step)) in left.iter().zip(right).enumerate() {
                let offset = i as u16;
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
            return "GPU 频率归零未确认 (需运行在 X11/Coolbits 权限下)".to_string();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_configs_keep_the_automatic_fan_table() {
        let encoded = serde_json::to_string(&CustomTuningConfig::default()).unwrap();
        assert!(!encoded.contains("curve"));
        let cfg: CustomTuningConfig = serde_json::from_str(&encoded).unwrap();
        assert_eq!(cfg.fan_tables().unwrap()[0], [48, 56, 64, 80, 88, 96, 112, 128, 144, 160]);
        assert_eq!(fan_steps(20, None).unwrap()[0], 30);
    }

    #[test]
    fn manual_tables_must_be_ordered_and_match_the_limit() {
        let mut curve = [30, 45, 50, 58, 80, 87, 90, 100, 120, 160];
        assert_eq!(fan_steps(80, Some(curve)).unwrap(), curve);
        assert!(fan_steps(65, Some(curve)).is_err());
        curve[4] = 40;
        assert!(fan_steps(80, Some(curve)).is_err());
        curve[0] = 29;
        assert!(fan_steps(80, Some(curve)).is_err());
    }
}
