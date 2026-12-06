// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

use crate::ec::{EcInterface, registers::*};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerformanceMode {
    Rage = 0,
    Balanced = 1,
    Office = 2,
    Custom = 3,
}

impl PerformanceMode {
    pub fn try_from_i32(val: i32) -> Option<Self> {
        match val {
            0 => Some(PerformanceMode::Rage),
            1 => Some(PerformanceMode::Balanced),
            2 => Some(PerformanceMode::Office),
            3 => Some(PerformanceMode::Custom),
            _ => None,
        }
    }

    pub fn from_i32(val: i32) -> Self {
        Self::try_from_i32(val).unwrap_or(PerformanceMode::Balanced)
    }

    pub fn to_i32(&self) -> i32 {
        *self as i32
    }

    pub fn name(&self) -> &'static str {
        match self {
            PerformanceMode::Rage => "狂暴模式 (Rage)",
            PerformanceMode::Balanced => "均衡模式 (Balanced)",
            PerformanceMode::Office => "办公模式 (Office)",
            PerformanceMode::Custom => "自定义模式 (Custom)",
        }
    }

    pub fn base_ec_val(&self) -> u8 {
        match self {
            PerformanceMode::Rage => 0x10,
            PerformanceMode::Balanced => 0x00,
            PerformanceMode::Office => 0xa0,
            PerformanceMode::Custom => 0x80,
        }
    }

    pub fn ec_mode_index(&self) -> u8 {
        match self {
            PerformanceMode::Rage => 0x02,
            PerformanceMode::Balanced => 0x00,
            PerformanceMode::Office => 0x01,
            PerformanceMode::Custom => 0x03,
        }
    }

    pub fn next(&self) -> Self {
        match self {
            PerformanceMode::Rage => PerformanceMode::Balanced,
            PerformanceMode::Balanced => PerformanceMode::Office,
            PerformanceMode::Office => PerformanceMode::Rage,
            PerformanceMode::Custom => PerformanceMode::Rage,
        }
    }
}

pub struct ProfileManager {
    ec: EcInterface,
}

impl ProfileManager {
    pub fn new() -> Self {
        Self {
            ec: EcInterface::new(),
        }
    }

    pub fn apply_mode(&self, mode: PerformanceMode) -> Result<String, String> {
        let val_mafan = mode.base_ec_val();
        let val_idx = mode.ec_mode_index() & 0x1F;

        let new_ab = self.ec.with_lock(|ec| -> Result<u8, String> {
            if mode == PerformanceMode::Custom {
                ec.write(ADDR_CUSTOM_ENABLE, FLAG_CUSTOM_ENABLE)?;
            } else {
                ec.write(ADDR_CUSTOM_ENABLE, FLAG_CUSTOM_DISABLE)?;
            }

            ec.write(ADDR_MAFAN, val_mafan)?;

            let cur_ab = ec.read(ADDR_MODE_INDEX)?;
            let new_ab = (cur_ab & 0xE0) | val_idx;
            ec.write(ADDR_MODE_INDEX, new_ab)?;
            Ok(new_ab)
        })?;

        let msg = format!(
            "成功切换为 {} (EC 0x0751写入0x{:02X}, 0x07AB写入0x{:02X})",
            mode.name(),
            val_mafan,
            new_ab
        );
        crate::log_debug!("[性能模式] {}", msg);
        Ok(msg)
    }

    pub fn set_fan_boost(&self, enabled: bool, current_mode: PerformanceMode) -> Result<String, String> {
        if enabled {
            self.ec.with_lock(|ec| -> Result<(), String> {
                let cur = ec.read(ADDR_TRIGGER)?;
                let on_val = (cur & !FLAG_WINLOCK_TRIGGER & !FLAG_RGB_TRIGGER) | FLAG_FAN_BOOST;
                ec.write(ADDR_TRIGGER, on_val)?;
                Ok(())
            })?;

            let msg = "暴风强冷已启动！(EC 0x0767 置位 0x04，双风扇 100% 极速狂转)".to_string();
            crate::log_debug!("[风扇强冷] {}", msg);
            Ok(msg)
        } else {
            self.ec.with_lock(|ec| -> Result<(), String> {
                let cur = ec.read(ADDR_TRIGGER)?;
                let off_val = cur & !FLAG_FAN_BOOST & !FLAG_WINLOCK_TRIGGER & !FLAG_RGB_TRIGGER;
                ec.write(ADDR_TRIGGER, off_val)?;
                Ok(())
            })?;
            self.apply_mode(current_mode)?;

            let msg = format!(
                "暴风强冷已关闭，恢复 {} 默认转速 (EC 0x0751 写入 0x{:02X})",
                current_mode.name(),
                current_mode.base_ec_val()
            );
            crate::log_debug!("[风扇强冷] {}", msg);
            Ok(msg)
        }
    }

    pub fn get_fan_boost_status(&self) -> Option<bool> {
        self.ec
            .read(ADDR_STATUS_BYTE)
            .ok()
            .map(|val| (val & FLAG_STATUS_FAN_BOOST) != 0)
    }

    pub fn get_current_mode(&self) -> PerformanceMode {
        if let Ok(val) = self.ec.read(ADDR_MAFAN) {
            match val {
                0x10 => return PerformanceMode::Rage,
                0x00 => return PerformanceMode::Balanced,
                0xA0 => return PerformanceMode::Office,
                0x80 => return PerformanceMode::Custom,
                _ => {}
            }
        }
        if let Ok(val) = self.ec.read(ADDR_MODE_INDEX) {
            match val & 0x1F {
                0x02 => PerformanceMode::Rage,
                0x00 => PerformanceMode::Balanced,
                0x01 => PerformanceMode::Office,
                0x03 => PerformanceMode::Custom,
                _ => PerformanceMode::Balanced,
            }
        } else {
            PerformanceMode::Balanced
        }
    }
}

impl Default for ProfileManager {
    fn default() -> Self {
        Self::new()
    }
}
