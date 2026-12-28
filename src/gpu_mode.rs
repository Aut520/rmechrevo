// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

use std::fs;
use std::path::Path;
use std::process::Command;

pub const EFIVAR_PATH: &str =
    "/sys/firmware/efi/efivars/OemMagicVariable-9f33f85c-13ca-4fd1-9c4a-96217722c593";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuOutputMode {
    Hybrid,
    Direct,
    Unknown,
}

impl GpuOutputMode {
    pub fn name(&self) -> &'static str {
        match self {
            GpuOutputMode::Hybrid => "混合输出 (Hybrid)",
            GpuOutputMode::Direct => "独显直连 (dGPU Only)",
            GpuOutputMode::Unknown => "未知模式",
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            GpuOutputMode::Direct => "direct",
            GpuOutputMode::Hybrid => "hybrid",
            GpuOutputMode::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimePower {
    On,
    Off,
    Unknown,
}

pub struct GpuModeManager;

impl GpuModeManager {
    pub fn detect_nvram_mode() -> GpuOutputMode {
        if let Ok(data) = fs::read(EFIVAR_PATH) {
            if data.len() >= 0x67 {
                match data[0x66] {
                    0x01 => return GpuOutputMode::Direct,
                    0x00 => return GpuOutputMode::Hybrid,
                    _ => {}
                }
            }
        }
        GpuOutputMode::Unknown
    }

    pub fn detect_current_mode() -> GpuOutputMode {
        let Ok(entries) = fs::read_dir("/sys/class/drm") else {
            return GpuOutputMode::Unknown;
        };
        let mut found = None;
        for entry in entries {
            let Ok(entry) = entry else {
                return GpuOutputMode::Unknown;
            };
            if !entry.file_name().to_string_lossy().contains("-eDP-") {
                continue;
            }
            let status = fs::read_to_string(entry.path().join("status"));
            match status.as_deref().map(str::trim) {
                Ok("connected") => {}
                Ok("disconnected") => continue,
                _ => return GpuOutputMode::Unknown,
            }
            let vendor = Self::connector_vendor(&entry.path());
            let mode = match vendor.as_deref() {
                Some("0x10de") => GpuOutputMode::Direct,
                Some("0x1002" | "0x8086") => GpuOutputMode::Hybrid,
                _ => return GpuOutputMode::Unknown,
            };
            if found.is_some_and(|prev| prev != mode) {
                return GpuOutputMode::Unknown;
            }
            found = Some(mode);
        }
        found.unwrap_or(GpuOutputMode::Unknown)
    }

    fn connector_vendor(connector: &Path) -> Option<String> {
        let path = fs::canonicalize(connector).ok()?;
        Some(
            fs::read_to_string(path.parent()?.join("device/vendor"))
                .ok()?
                .trim()
                .to_ascii_lowercase(),
        )
    }

    fn external_output_in_use() -> bool {
        let Ok(mut entries) = fs::read_dir("/sys/class/drm") else {
            return true;
        };
        entries.any(|entry| {
            let Ok(entry) = entry else { return true };
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with("card") || !name.contains('-') || name.contains("-eDP-") {
                return false;
            }
            let p = entry.path();
            if fs::read_to_string(p.join("status")).is_ok_and(|s| s.trim() == "disconnected") {
                return false;
            }
            !matches!(
                Self::connector_vendor(&p).as_deref(),
                Some("0x1002" | "0x8086")
            )
        })
    }

    pub fn switch_mode(target: GpuOutputMode) -> Result<String, String> {
        let path = Path::new(EFIVAR_PATH);
        if !path.exists() {
            return Err(
                "找不到 OemMagicVariable NVRAM 节点，系统可能未以 UEFI 启动或未挂载 efivarfs"
                    .into(),
            );
        }

        let mut data = fs::read(path).map_err(|e| format!("读取 efivar 失败: {}", e))?;
        if data.len() != 184 {
            return Err(format!(
                "efivar 长度异常: {} 字节 (预期 184 字节)，中止修改以保护主板",
                data.len()
            ));
        }

        let target_byte = match target {
            GpuOutputMode::Hybrid => 0x00,
            GpuOutputMode::Direct => 0x01,
            GpuOutputMode::Unknown => return Err("无效的目标模式".into()),
        };

        let old_byte = data[0x66];
        if old_byte == target_byte {
            return Ok(format!("当前已是 {}，无需改动", target.name()));
        }

        let change_flag = |flag: &str| -> Result<(), String> {
            let r = Command::new("chattr")
                .args([flag, EFIVAR_PATH])
                .output()
                .map_err(|e| format!("无法调整 EFI 属性: {e}"))?;
            if r.status.success() {
                Ok(())
            } else {
                Err(format!(
                    "调整 EFI 属性 {flag} 失败：{}",
                    String::from_utf8_lossy(&r.stderr)
                ))
            }
        };
        change_flag("-i")?;
        data[0x66] = target_byte;
        let written = fs::write(path, &data).map_err(|e| format!("写入 efivar 失败: {e}"));
        let restored = change_flag("+i");
        restored?;
        written?;
        if Self::detect_nvram_mode() != target {
            return Err("显卡启动配置回读不一致".into());
        }

        Ok(format!(
            "成功修改显卡模式为 {} (0x66: 0x{:02x} -> 0x{:02x})。注意：必须重启电脑后生效！",
            target.name(),
            old_byte,
            target_byte
        ))
    }

    pub fn set_dgpu_runtime_power(
        power_on: bool,
        state: &mut RuntimePower,
    ) -> Result<String, String> {
        let live = Self::detect_current_mode();
        let external = !power_on && Self::external_output_in_use();
        crate::ec::EcInterface::new().with_lock(|ec| {
            Self::transition(live, external, power_on, state, |method| {
                ec.acpi_call_raw(method).map(|_| ())
            })
        })
    }

    fn transition(
        live: GpuOutputMode,
        external: bool,
        power_on: bool,
        state: &mut RuntimePower,
        mut call: impl FnMut(&str) -> Result<(), String>,
    ) -> Result<String, String> {
        const ON: &str = r"\_SB.PCI0.GPP0.PG00._ON";
        if power_on {
            if live != GpuOutputMode::Hybrid && *state == RuntimePower::On {
                return Err("当前拓扑不支持运行时供电切换".into());
            }
            call(ON)?;
            *state = RuntimePower::On;
            return Ok("已恢复独显供电".into());
        }
        if live != GpuOutputMode::Hybrid {
            return Err("未确认内屏由核显驱动，拒绝切断独显供电".into());
        }
        if external {
            return Err("检测到独显或未知外接显示输出，请先断开外接显示器".into());
        }
        if *state != RuntimePower::On {
            return Err("请先恢复独显供电，确认状态后再试".into());
        }
        for method in [
            r"\_SB.PCI0.GPP0.PG00._OFF",
            r"\_SB.PCI0.GPP0.PEGP.GC6I",
            r"\_SB.PCI0.GPP0.GSTA",
        ] {
            if let Err(error) = call(method) {
                return match call(ON) {
                    Ok(()) => {
                        *state = RuntimePower::On;
                        Err(format!("{error}；已恢复供电"))
                    }
                    Err(re) => {
                        *state = RuntimePower::Unknown;
                        Err(format!("{error}；供电恢复失败：{re}，状态未知"))
                    }
                };
            }
        }
        *state = RuntimePower::Off;
        Ok("独显已断电，当前仅使用核显".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn non_live_hybrid_and_external_outputs_never_power_off() {
        for (mode, external) in [
            (GpuOutputMode::Direct, false),
            (GpuOutputMode::Unknown, false),
            (GpuOutputMode::Hybrid, true),
        ] {
            assert!(
                GpuModeManager::transition(
                    mode,
                    external,
                    false,
                    &mut RuntimePower::On,
                    |_| panic!("no ACPI writes")
                )
                .is_err()
            );
        }
    }
    #[test]
    fn every_failed_step_attempts_power_recovery() {
        for failed in 0..3 {
            for recovery in [true, false] {
                let mut state = RuntimePower::On;
                let mut methods = vec![];
                let r = GpuModeManager::transition(
                    GpuOutputMode::Hybrid,
                    false,
                    false,
                    &mut state,
                    |m| {
                        methods.push(m.to_owned());
                        if methods.len() == failed + 1 || (!recovery && m.ends_with("_ON")) {
                            Err("fake failure".into())
                        } else {
                            Ok(())
                        }
                    },
                );
                assert!(r.is_err());
                assert!(methods.last().unwrap().ends_with("_ON"));
                assert_eq!(
                    state,
                    if recovery {
                        RuntimePower::On
                    } else {
                        RuntimePower::Unknown
                    }
                );
            }
        }
    }
}
