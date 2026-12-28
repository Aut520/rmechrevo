// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

use crate::ec::{EcInterface, EcLocked, registers::*};
use crate::mode::Settings;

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
            PerformanceMode::Rage => MODE_RAGE_BASE,
            PerformanceMode::Balanced => MODE_BALANCED_BASE,
            PerformanceMode::Office => MODE_OFFICE_BASE,
            PerformanceMode::Custom => MODE_CUSTOM_BASE,
        }
    }

    pub fn ec_mode_index(&self) -> u8 {
        match self {
            PerformanceMode::Rage => MODE_RAGE_INDEX,
            PerformanceMode::Balanced => MODE_BALANCED_INDEX,
            PerformanceMode::Office => MODE_OFFICE_INDEX,
            PerformanceMode::Custom => MODE_CUSTOM_INDEX,
        }
    }

    fn from_index(index: u8) -> Option<Self> {
        match index & 0x1f {
            MODE_RAGE_INDEX => Some(Self::Rage),
            MODE_BALANCED_INDEX => Some(Self::Balanced),
            MODE_OFFICE_INDEX => Some(Self::Office),
            MODE_CUSTOM_INDEX => Some(Self::Custom),
            _ => None,
        }
    }

    fn from_control(control: u8) -> Option<Self> {
        match control & !FLAG_MAFAN_BOOST {
            MODE_RAGE_BASE => Some(Self::Rage),
            MODE_BALANCED_BASE => Some(Self::Balanced),
            MODE_OFFICE_BASE => Some(Self::Office),
            MODE_CUSTOM_BASE => Some(Self::Custom),
            _ => None,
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

#[derive(Clone, Copy)]
struct FanReadback {
    control: u8,
    status: u8,
}

impl FanReadback {
    fn read(ec: &EcLocked<'_>) -> Result<Self, String> {
        Ok(Self {
            status: ec.read(ADDR_STATUS_BYTE)?,
            control: ec.read(ADDR_MAFAN)?,
        })
    }

    fn active(self) -> bool {
        self.status & FLAG_STATUS_FAN_BOOST != 0
            || (self.control & FLAG_MAFAN_BOOST != 0
                && PerformanceMode::from_control(self.control).is_some())
    }

    fn mode(
        self,
        read_index: impl FnOnce() -> Result<u8, String>,
    ) -> Result<PerformanceMode, String> {
        // 主控字被强冷占用时，基础档位仍在 0x07AB 低五位。
        if self.control != FLAG_MAFAN_BOOST {
            if let Some(mode) = PerformanceMode::from_control(self.control) {
                return Ok(mode);
            }
            if !self.active() {
                return Err(format!("无法识别性能档位（{self}）"));
            }
        }
        let index = read_index()?;
        PerformanceMode::from_index(index)
            .ok_or_else(|| format!("无法确认基础档位（{self}，0x07AB=0x{index:02X}）"))
    }

    fn confirm(self, enabled: bool, previous_control: Option<u8>) -> Result<String, String> {
        let action = if enabled { "开启" } else { "关闭" };
        if self.active() != enabled {
            return Err(format!("暴风强冷未确认{action}（{self}）"));
        }
        if enabled && self.status & FLAG_STATUS_FAN_BOOST == 0 {
            if previous_control != Some(self.control) {
                return Err(format!("暴风强冷未确认开启，控制位不稳定（{self}）"));
            }
            return Ok(format!("暴风强冷控制位持续有效，状态位未置位（{self}）"));
        }
        Ok(format!("暴风强冷已{action}（{self}）"))
    }

    fn wait_for(
        enabled: bool,
        mut read: impl FnMut() -> Result<Self, String>,
    ) -> Result<String, String> {
        // 优先等状态位。超时后再检查最后两次控制字，避免把单次脉冲当成强冷。
        let mut previous_control = None;
        for delay in [25, 50, 75, 100, 150, 200, 200, 200] {
            let sample = read().ok();
            if let Some(s) = sample
                && let Ok(message) = s.confirm(enabled, None)
            {
                return Ok(message);
            }
            previous_control = sample.map(|s| s.control);
            std::thread::sleep(std::time::Duration::from_millis(delay));
        }
        read()?.confirm(enabled, previous_control)
    }
}

impl std::fmt::Display for FanReadback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "0x0751=0x{:02X}，0x0768=0x{:02X}",
            self.control, self.status
        )
    }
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

    pub fn set_boost_flag(&self, enabled: bool) -> Result<(), String> {
        self.ec.read_modify_write(
            ADDR_TRIGGER,
            !(FLAG_FAN_BOOST | FLAG_WINLOCK_TRIGGER | FLAG_RGB_TRIGGER),
            if enabled { FLAG_FAN_BOOST } else { 0 },
        )
    }

    pub fn get_fan_boost_status(&self) -> Option<bool> {
        self.ec
            .with_lock(FanReadback::read)
            .ok()
            .map(FanReadback::active)
    }

    pub(crate) fn verify_boost(&self) -> Result<String, String> {
        FanReadback::wait_for(true, || self.ec.with_lock(FanReadback::read))
    }

    fn readback(&self) -> Result<(Settings, FanReadback), String> {
        self.ec.with_lock(|ec| {
            let sample = FanReadback::read(ec)?;
            let mode = sample.mode(|| ec.read(ADDR_MODE_INDEX))?;
            let custom = ec.read(ADDR_CUSTOM_ENABLE)? & FLAG_CUSTOM_ENABLE != 0;
            if custom != (mode == PerformanceMode::Custom) {
                return Err(format!("自定义开关与性能档位不一致（{sample}）"));
            }
            let silent = mode == PerformanceMode::Rage
                && ec.read(ADDR_SILENT_TURBO)? & FLAG_SILENT_TURBO_ON != 0;
            let fan = sample.active();
            Ok((Settings { mode, silent, fan }, sample))
        })
    }

    pub(crate) fn read_mode(&self) -> Option<Settings> {
        self.readback().ok().map(|(settings, _)| settings)
    }

    pub(crate) fn verify_mode(&self, target: Settings) -> Result<String, String> {
        FanReadback::wait_for(target.fan, || {
            let (actual, sample) = self.readback()?;
            if actual.mode != target.mode {
                return Err(format!(
                    "性能模式回读不一致：期望{}，实际{}（{sample}）",
                    target.mode.name(),
                    actual.mode.name()
                ));
            }
            if actual.silent != target.silent {
                return Err(format!("静音狂暴状态回读不一致（{sample}）"));
            }
            Ok(sample)
        })
    }
}

impl Default for ProfileManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PerformanceMode::*;

    #[test]
    fn boost_override_preserves_the_base_mode_and_ignores_brightness() {
        for mode in [Balanced, Office, Rage, Custom] {
            for brightness in [0x00, 0x20, 0x40, 0x60, 0x80] {
                let index = brightness | mode.ec_mode_index();
                for control in [0x40, mode.base_ec_val() | 0x40] {
                    let sample = FanReadback { control, status: 0 };
                    assert_eq!(sample.mode(|| Ok(index)), Ok(mode));
                    assert!(sample.active());
                }
            }
            let sample = FanReadback {
                control: mode.base_ec_val(),
                status: 0x04,
            };
            assert_eq!(sample.mode(|| panic!("unexpected index read")), Ok(mode));
            assert!(sample.active());
            assert!(
                !FanReadback {
                    status: 0x01,
                    ..sample
                }
                .active()
            );
        }
    }

    #[test]
    fn invalid_control_or_index_never_defaults_to_balanced() {
        let sample = FanReadback {
            control: 0x40,
            status: 0,
        };
        assert!(sample.mode(|| Err("read failed".into())).is_err());
        assert!(sample.mode(|| Ok(0x9f)).is_err());
        let unknown = FanReadback {
            control: 0xff,
            status: 0,
        };
        assert!(unknown.mode(|| Ok(0x00)).is_err());
        assert!(!unknown.active());
    }

    #[test]
    fn only_confirmed_boost_can_use_the_index_for_an_unknown_control() {
        let sample = FanReadback {
            control: 0x01,
            status: 0x04,
        };
        assert_eq!(sample.mode(|| Ok(0x62)), Ok(Rage));
        assert!(
            sample
                .confirm(true, None)
                .unwrap()
                .contains("0x0751=0x01，0x0768=0x04")
        );
        let off = FanReadback {
            status: 0,
            ..sample
        };
        assert!(off.mode(|| Ok(0x62)).is_err());
        assert!(
            off.confirm(true, None)
                .unwrap_err()
                .contains("0x0751=0x01，0x0768=0x00")
        );
    }

    #[test]
    fn a_single_control_pulse_is_not_boost_confirmation() {
        let control_only = FanReadback {
            control: 0x40,
            status: 0,
        };
        assert!(control_only.confirm(true, None).is_err());
        assert!(control_only.confirm(true, Some(0x50)).is_err());
        assert!(
            control_only
                .confirm(true, Some(0x40))
                .unwrap()
                .contains("状态位未置位")
        );
        assert!(control_only.confirm(false, None).is_err());
        let mut samples = [
            control_only,
            FanReadback {
                status: 4,
                ..control_only
            },
        ]
        .into_iter();
        let ack = FanReadback::wait_for(true, || Ok(samples.next().unwrap())).unwrap();
        assert!(ack.contains("0x0768=0x04"));
    }
}
