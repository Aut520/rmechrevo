// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Default)]
pub struct SensorReadings {
    pub cpu_temp: Option<f32>,
    pub gpu_temp: Option<f32>,
    pub fan_cpu_rpm: Option<u32>,
    pub fan_gpu_rpm: Option<u32>,
    pub fan_source: FanSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FanSource {
    UniwillHwmon(PathBuf),
    EcDirect,
    Unavailable,
}

impl Default for FanSource {
    fn default() -> Self {
        FanSource::Unavailable
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemDriverStatus {
    pub is_uniwill_loaded: bool,
    pub has_hwmon_fans: bool,
    pub has_acpi_call: bool,
    pub bios_version: String,
    pub product_name: String,
    pub cpu_name: String,
    pub gpu_name: String,
    pub gpu_mode: String,
}

pub struct HardwareSensors;

impl HardwareSensors {
    pub fn read_all() -> SensorReadings {
        let cpu_temp = Self::read_cpu_temp();
        let gpu_temp = Self::read_gpu_temp();

        let (fan_cpu_rpm, fan_gpu_rpm, fan_source) = match Self::read_hwmon_fans() {
            Some((c_rpm, g_rpm, path)) => (c_rpm, g_rpm, FanSource::UniwillHwmon(path)),
            None => Self::read_ec_fans(),
        };

        SensorReadings {
            cpu_temp,
            gpu_temp,
            fan_cpu_rpm,
            fan_gpu_rpm,
            fan_source,
        }
    }

    pub fn get_system_status() -> SystemDriverStatus {
        let is_uniwill_loaded = Path::new("/sys/bus/platform/drivers/uniwill").exists()
            || Path::new("/sys/bus/platform/drivers/uniwill_wmi").exists()
            || Path::new("/sys/module/uniwill_laptop").exists()
            || Path::new("/sys/bus/platform/devices/INOU0000:00/super_key_enable").exists();
        let has_hwmon_fans = Self::read_hwmon_fans().is_some();
        let has_acpi_call = Path::new("/proc/acpi/call").exists();

        let bios_version = fs::read_to_string("/sys/class/dmi/id/bios_version")
            .unwrap_or_else(|_| "未知".to_string())
            .trim()
            .to_string();

        let product_name = fs::read_to_string("/sys/class/dmi/id/product_name")
            .unwrap_or_else(|_| "Uniwill Laptop".to_string())
            .trim()
            .to_string();

        let cpu_name = fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|info| {
                info.lines()
                    .find(|l| l.starts_with("model name"))
                    .and_then(|l| l.split(':').nth(1))
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| "--".to_string());

        let gpu_name = Self::read_gpu_name().unwrap_or_else(|| "--".to_string());
        let gpu_mode = crate::gpu_mode::GpuModeManager::detect_current_mode().name().to_string();

        SystemDriverStatus {
            is_uniwill_loaded,
            has_hwmon_fans,
            has_acpi_call,
            bios_version,
            product_name,
            cpu_name,
            gpu_name,
            gpu_mode,
        }
    }

    fn is_nvidia_pci_suspended() -> bool {
        let Ok(entries) = fs::read_dir("/sys/bus/pci/devices") else {
            return false;
        };
        for entry in entries.flatten() {
            let dev_path = entry.path();
            let Ok(vendor) = fs::read_to_string(dev_path.join("vendor")) else {
                continue;
            };
            if !vendor.trim().eq_ignore_ascii_case("0x10de") {
                continue;
            }
            let Ok(class) = fs::read_to_string(dev_path.join("class")) else {
                continue;
            };
            let class_lower = class.trim().to_ascii_lowercase();
            if !(class_lower.starts_with("0x0300") || class_lower.starts_with("0x0302")) {
                continue;
            }
            if let Ok(status) = fs::read_to_string(dev_path.join("power/runtime_status")) {
                if status.trim() == "suspended" {
                    return true;
                }
            }
        }
        false
    }

    fn read_hwmon_temp_by_name(target_name: &str) -> Option<f32> {
        let entries = fs::read_dir("/sys/class/hwmon").ok()?;
        for entry in entries.flatten() {
            let path = entry.path();
            if let Ok(name) = fs::read_to_string(path.join("name")) {
                if name.trim() == target_name {
                    if let Ok(val_str) = fs::read_to_string(path.join("temp1_input")) {
                        if let Ok(milli_c) = val_str.trim().parse::<f32>() {
                            return Some(milli_c / 1000.0);
                        }
                    }
                }
            }
        }
        None
    }

    fn read_cpu_temp() -> Option<f32> {
        Self::read_hwmon_temp_by_name("k10temp")
            .or_else(|| Self::read_hwmon_temp_by_name("acpitz"))
    }

    fn read_gpu_temp() -> Option<f32> {
        if !Self::is_nvidia_pci_suspended() {
            if let Ok(output) = Command::new("nvidia-smi")
                .args(["--query-gpu=temperature.gpu", "--format=csv,noheader,nounits"])
                .output()
            {
                if output.status.success() {
                    let s = String::from_utf8_lossy(&output.stdout);
                    if let Ok(temp) = s.trim().lines().next().unwrap_or("").parse::<f32>() {
                        return Some(temp);
                    }
                }
            }
        }

        Self::read_hwmon_temp_by_name("amdgpu")
    }

    fn read_gpu_name() -> Option<String> {
        if !Self::is_nvidia_pci_suspended() {
            if let Ok(output) = Command::new("nvidia-smi")
                .args(["--query-gpu=name", "--format=csv,noheader"])
                .output()
            {
                if output.status.success() {
                    let s = String::from_utf8_lossy(&output.stdout);
                    let name = s.trim().lines().next().unwrap_or("").to_string();
                    if !name.is_empty() {
                        return Some(name);
                    }
                }
            }
        }

        None
    }

    fn is_uniwill_hwmon(path: &Path) -> bool {
        let name_matches = fs::read_to_string(path.join("name"))
            .map(|n| n.trim().to_ascii_lowercase().contains("uniwill"))
            .unwrap_or(false);
        if name_matches {
            return true;
        }
        if path.to_string_lossy().contains("INOU0000") {
            return true;
        }
        fs::canonicalize(path)
            .map(|p| p.to_string_lossy().contains("INOU0000"))
            .unwrap_or(false)
    }

    fn read_hwmon_fans() -> Option<(Option<u32>, Option<u32>, PathBuf)> {
        let hwmon_dir = Path::new("/sys/class/hwmon");
        if let Ok(entries) = fs::read_dir(hwmon_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !Self::is_uniwill_hwmon(&path) {
                    continue;
                }
                let fan1 = fs::read_to_string(path.join("fan1_input"))
                    .ok()
                    .and_then(|s| s.trim().parse::<u32>().ok());
                let fan2 = fs::read_to_string(path.join("fan2_input"))
                    .ok()
                    .and_then(|s| s.trim().parse::<u32>().ok());

                if fan1.is_some() || fan2.is_some() {
                    return Some((fan1, fan2, path));
                }
            }
        }

        None
    }

    fn read_ec_fans() -> (Option<u32>, Option<u32>, FanSource) {
        if !Path::new("/proc/acpi/call").exists() {
            return (None, None, FanSource::Unavailable);
        }

        let ec = crate::ec::EcInterface::new();
        ec.with_lock(|locked| {
            let cpu_rpm = match (locked.read(0x0464), locked.read(0x0465)) {
                (Ok(hi), Ok(lo)) => Some(u16::from_be_bytes([hi, lo]) as u32),
                _ => None,
            };
            let gpu_rpm = match (locked.read(0x046B), locked.read(0x046C)) {
                (Ok(lo), Ok(hi)) => Some(u16::from_le_bytes([lo, hi]) as u32),
                _ => None,
            };

            if cpu_rpm.is_some() || gpu_rpm.is_some() {
                (cpu_rpm, gpu_rpm, FanSource::EcDirect)
            } else {
                (None, None, FanSource::Unavailable)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sensors() {
        let r = HardwareSensors::read_all();
        if let Some(t) = r.cpu_temp {
            assert!(t.is_finite());
        }
        if let Some(t) = r.gpu_temp {
            assert!(t.is_finite());
        }
    }
}
