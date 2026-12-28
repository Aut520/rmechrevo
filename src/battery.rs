// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

use crate::ec::{EcInterface, registers::*};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BatteryLimitMode {
    Standard = 0,
    Balanced = 1,
    Healthy = 2,
}

impl BatteryLimitMode {
    pub fn try_from_i32(val: i32) -> Option<Self> {
        match val {
            0 => Some(BatteryLimitMode::Standard),
            1 => Some(BatteryLimitMode::Balanced),
            2 => Some(BatteryLimitMode::Healthy),
            _ => None,
        }
    }

    pub fn from_i32(val: i32) -> Self {
        Self::try_from_i32(val).unwrap_or(BatteryLimitMode::Standard)
    }

    pub fn to_i32(&self) -> i32 {
        *self as i32
    }

    pub fn name(&self) -> &'static str {
        match self {
            BatteryLimitMode::Standard => "常规充满 (100%)",
            BatteryLimitMode::Balanced => "日常平衡 (80%)",
            BatteryLimitMode::Healthy => "长效养护 (60%)",
        }
    }

    pub fn thresholds(&self) -> (u8, u8) {
        match self {
            BatteryLimitMode::Standard => (100, 95),
            BatteryLimitMode::Balanced => (80, 75),
            BatteryLimitMode::Healthy => (60, 50),
        }
    }

    pub fn mode_byte(&self) -> u8 {
        match self {
            BatteryLimitMode::Healthy => 0x01,
            BatteryLimitMode::Balanced => 0x02,
            BatteryLimitMode::Standard => 0x00,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatteryInfo {
    pub capacity: u8,
    pub status: String,
    pub is_ac_online: bool,
    #[serde(default)]
    pub ac_known: bool,
    pub voltage: f32,
    pub current_ma: i32,
    pub power_w: f32,
    pub health_percent: u8,
    pub cycle_count: u32,
    pub charge_now_mah: u32,
    pub charge_full_mah: u32,
    pub charge_design_mah: u32,
    pub limit_mode: i32,
    #[serde(default)]
    pub limit_mode_reg: u8,
    pub limit_up: u8,
    pub limit_down: u8,
    pub hardware_status_msg: String,
}

pub struct BatteryManager;

impl BatteryManager {
    fn power_supplies(target_type: &str) -> Vec<PathBuf> {
        let Ok(entries) = fs::read_dir("/sys/class/power_supply") else {
            return vec![];
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        paths.retain(|path| {
            fs::read_to_string(path.join("type"))
                .is_ok_and(|t| t.trim().eq_ignore_ascii_case(target_type))
        });
        paths
    }

    fn ac_state<'a>(inputs: impl Iterator<Item = Option<&'a str>>) -> Option<bool> {
        let mut seen = false;
        let mut unknown = false;
        for online in inputs {
            match online.map(str::trim) {
                Some("1") => return Some(true),
                Some("0") => seen = true,
                _ => unknown = true,
            }
        }
        (seen && !unknown).then_some(false)
    }

    fn read_u64(path: &Path) -> Option<u64> {
        fs::read_to_string(path).ok()?.trim().parse().ok()
    }

    fn read_i64(path: &Path) -> Option<i64> {
        fs::read_to_string(path).ok()?.trim().parse().ok()
    }

    fn read_charge_or_energy_uah(
        bat_base: &Path,
        charge_name: &str,
        energy_name: &str,
        voltage_uv: u64,
    ) -> u64 {
        if let Some(val) = Self::read_u64(&bat_base.join(charge_name)) {
            return val;
        }
        if voltage_uv > 0 {
            if let Some(energy_uwh) = Self::read_u64(&bat_base.join(energy_name)) {
                return ((energy_uwh as u128 * 1_000_000) / voltage_uv as u128) as u64;
            }
        }
        0
    }

    fn read_sysfs_raw() -> Option<(BatteryInfo, String)> {
        let bat_base = Self::power_supplies("Battery").into_iter().next()?;
        let mains: Vec<_> = Self::power_supplies("Mains")
            .into_iter()
            .map(|p| fs::read_to_string(p.join("online")).ok())
            .collect();

        let capacity: u8 = Self::read_u64(&bat_base.join("capacity"))
            .map(|v| v.min(100) as u8)
            .unwrap_or(0);
        let raw_status = fs::read_to_string(bat_base.join("status"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let voltage_uv: u64 = Self::read_u64(&bat_base.join("voltage_now")).unwrap_or(0);
        let current_now = Self::read_i64(&bat_base.join("current_now"));
        let power_now = Self::read_i64(&bat_base.join("power_now"));

        let current_ua: i64 = match (current_now, power_now) {
            (Some(c), _) => c,
            (None, Some(p)) if voltage_uv > 0 => {
                ((p as i128 * 1_000_000) / voltage_uv as i128) as i64
            }
            _ => 0,
        };

        let charge_now_uah =
            Self::read_charge_or_energy_uah(&bat_base, "charge_now", "energy_now", voltage_uv);
        let charge_full_uah =
            Self::read_charge_or_energy_uah(&bat_base, "charge_full", "energy_full", voltage_uv);
        let charge_full_design_uah = Self::read_charge_or_energy_uah(
            &bat_base,
            "charge_full_design",
            "energy_full_design",
            voltage_uv,
        );
        let cycle_count: u32 = Self::read_u64(&bat_base.join("cycle_count"))
            .map(|v| v as u32)
            .unwrap_or(0);

        let ac = Self::ac_state(mains.iter().map(Option::as_deref));
        let is_ac_online = ac.unwrap_or(false);

        let voltage = (voltage_uv as f32) / 1_000_000.0;
        let current_ma = (current_ua / 1000) as i32;
        let power_w = if let Some(p) = power_now {
            (p.abs() as f32) / 1_000_000.0
        } else {
            voltage * (current_ma.abs() as f32 / 1000.0)
        };

        let health_percent = if charge_full_design_uah > 0 && charge_full_uah > 0 {
            ((charge_full_uah as f32 / charge_full_design_uah as f32) * 100.0).clamp(0.0, 100.0)
                as u8
        } else {
            0
        };

        let status = match raw_status.as_str() {
            "Charging" => "正在充电".to_string(),
            "Discharging" => "电池放电中".to_string(),
            "Full" => "已充满".to_string(),
            _ => {
                if is_ac_online {
                    "未充电 (电源接通)".to_string()
                } else {
                    "未充电".to_string()
                }
            }
        };

        let info = BatteryInfo {
            capacity,
            status,
            is_ac_online,
            ac_known: ac.is_some(),
            voltage,
            current_ma,
            power_w,
            health_percent,
            cycle_count,
            charge_now_mah: (charge_now_uah / 1000) as u32,
            charge_full_mah: (charge_full_uah / 1000) as u32,
            charge_design_mah: (charge_full_design_uah / 1000) as u32,
            limit_mode: -1,
            limit_mode_reg: 0,
            limit_up: 0,
            limit_down: 0,
            hardware_status_msg: String::new(),
        };

        Some((info, raw_status))
    }

    pub fn read_sysfs_snapshot() -> Option<BatteryInfo> {
        Self::read_sysfs_raw().map(|(info, _)| info)
    }

    pub fn set_limit(mode: BatteryLimitMode) -> Result<String, String> {
        let (up, down) = mode.thresholds();
        let mode_byte = mode.mode_byte();

        let ec = EcInterface::new();
        let (readback_mode, readback_up, readback_down) = ec.with_lock(|locked_ec| -> Result<(u8, u8, u8), String> {
            locked_ec.write(ADDR_BAT_LIMIT_MODE, mode_byte)?;
            locked_ec.write(ADDR_BAT_LIMIT_UP, up)?;
            locked_ec.write(ADDR_BAT_LIMIT_DOWN, down)?;

            let rb_mode = locked_ec.read(ADDR_BAT_LIMIT_MODE)?;
            let rb_up = locked_ec.read(ADDR_BAT_LIMIT_UP)?;
            let rb_down = locked_ec.read(ADDR_BAT_LIMIT_DOWN)?;

            if rb_mode != mode_byte || rb_up != up || rb_down != down {
                return Err(format!(
                    "EC 限充参数回读校验不一致: 期望 (0x{:02X}, {}, {}), 实际 (0x{:02X}, {}, {})",
                    mode_byte, up, down, rb_mode, rb_up, rb_down
                ));
            }
            Ok((rb_mode, rb_up, rb_down))
        })?;

        let msg = format!(
            "已成功向 EC 双通道下发硬件限充参数：{} (模式锁存: 0x{:02X} [0x074F], 充电上限: {}% [0x07B9=0x{:02X}], 保护下限: {}% [0x07D0=0x{:02X}])",
            mode.name(),
            readback_mode,
            readback_up,
            readback_up,
            readback_down,
            readback_down
        );
        println!("[电池养护] {}", msg);
        Ok(msg)
    }

    pub(crate) fn read_limit() -> Option<BatteryLimitMode> {
        EcInterface::new().with_lock(|ec| {
            let byte = ec.read(ADDR_BAT_LIMIT_MODE).ok()?;
            let pair = (
                ec.read(ADDR_BAT_LIMIT_UP).ok()?,
                ec.read(ADDR_BAT_LIMIT_DOWN).ok()?,
            );
            [
                BatteryLimitMode::Healthy,
                BatteryLimitMode::Balanced,
                BatteryLimitMode::Standard,
            ]
            .into_iter()
            .find(|m| m.mode_byte() == byte && m.thresholds() == pair)
        })
    }

    pub fn get_battery_info(current_mode: Option<BatteryLimitMode>) -> BatteryInfo {
        let (mut info, raw_status) = Self::read_sysfs_raw().unwrap_or_else(|| {
            (
                BatteryInfo {
                    capacity: 0,
                    status: "未检测到电池".to_string(),
                    is_ac_online: false,
                    ac_known: false,
                    voltage: 0.0,
                    current_ma: 0,
                    power_w: 0.0,
                    health_percent: 0,
                    cycle_count: 0,
                    charge_now_mah: 0,
                    charge_full_mah: 0,
                    charge_design_mah: 0,
                    limit_mode: current_mode.map_or(-1, |m| m.to_i32()),
                    limit_mode_reg: 0,
                    limit_up: 0,
                    limit_down: 0,
                    hardware_status_msg: String::new(),
                },
                String::new(),
            )
        });

        let ec = EcInterface::new();
        if info.cycle_count == 0 {
            if let Ok(ec_cycle) = ec.with_lock(|locked_ec| -> Result<u32, String> {
                let lo = locked_ec.read(ADDR_BT1_CYCLE_LO)?;
                let hi = locked_ec.read(ADDR_BT1_CYCLE_HI)?;
                Ok(((hi as u32) << 8) | (lo as u32))
            }) {
                info.cycle_count = ec_cycle;
            }
        }

        let (limit_up, limit_down) = current_mode.map(|m| m.thresholds()).unwrap_or_default();
        let limit_mode_reg = current_mode.map(|m| m.mode_byte()).unwrap_or_default();

        let (status_cn, hardware_msg) = match raw_status.as_str() {
            "Charging" => (
                "正在充电".to_string(),
                format!(
                    "EC 正在充电中，达到设定上限 ({}%) 时主板将自动切断充电回路",
                    limit_up
                ),
            ),
            "Discharging" => (
                "电池放电中".to_string(),
                "已断开外部适配器，系统当前完全依赖动力电池供电运行".to_string(),
            ),
            "Full" => (
                "已充满".to_string(),
                "电池电量已达上限，EC 处于停止充电维持模式".to_string(),
            ),
            _ => {
                if info.is_ac_online && info.capacity >= limit_up && limit_up > 0 && limit_up < 100
                {
                    (
                        "未充电 (适配器直通)".to_string(),
                        format!(
                            "当前电量 ({}%) 高于养护设定阈值 ({}%)：EC 已物理切断电池充电通路，由电源适配器直接给主板供电保护电芯。待使用或自然放电至 {}% 以下再次插电，将锁定在该养护区间。",
                            info.capacity, limit_up, limit_up
                        ),
                    )
                } else if info.is_ac_online {
                    (
                        "未充电 (电源接通)".to_string(),
                        "电源已接通，当前未在充电".to_string(),
                    )
                } else {
                    ("未充电".to_string(), "电池处于空闲待机状态".to_string())
                }
            }
        };

        info.limit_mode = current_mode.map_or(-1, |m| m.to_i32());
        info.limit_mode_reg = limit_mode_reg;
        info.limit_up = limit_up;
        info.limit_down = limit_down;
        info.status = status_cn;
        info.hardware_status_msg = if current_mode.is_some() {
            hardware_msg
        } else {
            "限充状态尚未确认".into()
        };
        info
    }
}

#[cfg(test)]
mod tests {
    use super::BatteryManager;
    #[test]
    fn unknown_ac_is_not_a_battery_transition() {
        for (inputs, expected) in [
            (vec![], None),
            (vec![None], None),
            (vec![Some("0"), None], None),
            (vec![Some("1"), None], Some(true)),
            (vec![Some("0")], Some(false)),
            (vec![Some("0"), Some("1")], Some(true)),
        ] {
            assert_eq!(BatteryManager::ac_state(inputs.into_iter()), expected);
        }
    }
}
