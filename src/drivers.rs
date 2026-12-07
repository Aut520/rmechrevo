// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemHardwareInfo {
    pub product_name: String,
    pub board_name: String,
    pub bios_version: String,
    pub bios_date: String,
    pub ec_version: String,
    pub cpu_model: String,
    pub gpu_model: String,
    pub kernel_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriverStatus {
    pub ready: bool,
    pub acpi_call_loaded: bool,
    pub acpi_call_installed: bool,
    pub uniwill_loaded: bool,
    pub hotkey_ready: bool,
    pub hotkey_device: Option<String>,
    pub hotkey_name: Option<String>,
    pub message: String,
    pub hardware_info: SystemHardwareInfo,
}

impl Default for DriverStatus {
    fn default() -> Self {
        Self {
            ready: false,
            acpi_call_loaded: false,
            acpi_call_installed: false,
            uniwill_loaded: false,
            hotkey_ready: false,
            hotkey_device: None,
            hotkey_name: None,
            message: "未初始化检测".into(),
            hardware_info: SystemHardwareInfo {
                product_name: "--".into(),
                board_name: "--".into(),
                bios_version: "--".into(),
                bios_date: "--".into(),
                ec_version: "--".into(),
                cpu_model: "--".into(),
                gpu_model: "--".into(),
                kernel_version: "--".into(),
            },
        }
    }
}

pub struct DriverManager;

impl DriverManager {
    const ACPI_CALL_PATH: &'static str = "/proc/acpi/call";

    fn detect_cpu_model() -> Option<String> {
        let content = fs::read_to_string("/proc/cpuinfo").ok()?;
        for line in content.lines() {
            if let Some(rest) = line.strip_prefix("model name") {
                if let Some((_, val)) = rest.split_once(':') {
                    let cleaned = val
                        .trim()
                        .split(" with ")
                        .next()
                        .unwrap_or(val.trim())
                        .trim();
                    if !cleaned.is_empty() {
                        return Some(cleaned.to_string());
                    }
                }
            }
        }
        None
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

    fn detect_gpu_model() -> Option<String> {
        if !Self::is_nvidia_pci_suspended() {
            if let Ok(out) = Command::new("nvidia-smi")
                .args(["--query-gpu=name", "--format=csv,noheader"])
                .output()
            {
                if out.status.success() {
                    if let Some(first) = String::from_utf8_lossy(&out.stdout)
                        .lines()
                        .map(str::trim)
                        .find(|l| !l.is_empty())
                    {
                        return Some(first.to_string());
                    }
                }
            }
        }

        let out = Command::new("lspci").output().ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut fallback = None;
        for line in text.lines() {
            let lower = line.to_ascii_lowercase();
            if !(lower.contains("vga compatible controller") || lower.contains("3d controller")) {
                continue;
            }
            let desc = line.split_once(": ").map(|(_, v)| v.trim()).unwrap_or(line.trim());
            let friendly = if let (Some(l), Some(r)) = (desc.rfind('['), desc.rfind(']')) {
                if r > l + 1 {
                    let inner = desc[l + 1..r].trim();
                    if lower.contains("nvidia") && !inner.to_ascii_lowercase().starts_with("nvidia") {
                        format!("NVIDIA {}", inner)
                    } else {
                        inner.to_string()
                    }
                } else {
                    desc.to_string()
                }
            } else {
                desc.to_string()
            };

            if lower.contains("nvidia") {
                return Some(friendly);
            }
            if fallback.is_none() {
                fallback = Some(friendly);
            }
        }
        fallback
    }

    fn is_acpi_call_installed() -> bool {
        let checks: [(&str, &[&str]); 3] = [
            ("dpkg", &["-s", "acpi-call-dkms"]),
            ("pacman", &["-Q", "acpi_call-dkms"]),
            ("modinfo", &["acpi_call"]),
        ];
        checks.iter().any(|(cmd, args)| {
            Command::new(cmd)
                .args(*args)
                .output()
                .map(|out| out.status.success())
                .unwrap_or(false)
        })
    }

    pub fn check_status() -> DriverStatus {
        let mut status = DriverStatus::default();

        let dmi = Path::new("/sys/class/dmi/id");
        if dmi.exists() {
            let read_dmi = |field: &str, def: &str| -> String {
                fs::read_to_string(dmi.join(field))
                    .map(|s| s.trim().to_string())
                    .unwrap_or_else(|_| def.to_string())
            };

            let vendor = read_dmi("sys_vendor", "");
            let prod = read_dmi("product_name", "Unknown");
            status.hardware_info.product_name = if vendor.is_empty() || prod.starts_with(&vendor) {
                prod
            } else {
                format!("{} {}", vendor, prod)
            };
            status.hardware_info.board_name = read_dmi("board_name", "--");
            status.hardware_info.bios_version = read_dmi("bios_version", "--");
            status.hardware_info.bios_date = read_dmi("bios_date", "--");
            status.hardware_info.ec_version = read_dmi("ec_firmware_release", "--");
        }

        if let Some(cpu) = Self::detect_cpu_model() {
            status.hardware_info.cpu_model = cpu;
        }
        if let Some(gpu) = Self::detect_gpu_model() {
            status.hardware_info.gpu_model = gpu;
        }

        if let Ok(out) = Command::new("uname").arg("-sr").output() {
            status.hardware_info.kernel_version = String::from_utf8_lossy(&out.stdout).trim().to_string();
        }

        if Path::new(Self::ACPI_CALL_PATH).exists() {
            status.acpi_call_loaded = true;
            status.acpi_call_installed = true;
        } else {
            status.acpi_call_loaded = false;
            status.acpi_call_installed = Self::is_acpi_call_installed();
        }

        status.uniwill_loaded = Path::new("/sys/bus/platform/devices/INOU0000:00/super_key_enable").exists()
            || Path::new("/sys/bus/platform/drivers/uniwill_wmi").exists()
            || Path::new("/sys/bus/platform/drivers/uniwill").exists()
            || Path::new("/sys/module/uniwill_laptop").exists();

        if let Ok(entries) = fs::read_dir("/dev/input") {
            let mut hotkey_candidate = None;
            for entry in entries.flatten() {
                let path = entry.path();
                if let Some(file_name) = path.file_name().and_then(|f| f.to_str()) {
                    if file_name.starts_with("event") {
                        let sysfs_name_path = format!(
                            "/sys/class/input/{}/device/name",
                            file_name
                        );
                        if let Ok(name) = fs::read_to_string(&sysfs_name_path) {
                            let name_trim = name.trim();
                            if name_trim.contains("Mouse") || name_trim.contains("Touchpad") {
                                continue;
                            }
                            if name_trim.to_ascii_lowercase().contains("hotkey")
                                || name_trim.contains("Uniwill WMI")
                            {
                                status.hotkey_ready = true;
                                status.hotkey_device = Some(path.to_string_lossy().to_string());
                                status.hotkey_name = Some(name_trim.to_string());
                                break;
                            } else if name_trim.contains("UNIW") || name_trim.contains("mech") {
                                hotkey_candidate = Some((path.to_string_lossy().to_string(), name_trim.to_string()));
                            }
                        }
                    }
                }
            }
            if !status.hotkey_ready {
                if let Some((dev, name)) = hotkey_candidate {
                    status.hotkey_ready = true;
                    status.hotkey_device = Some(dev);
                    status.hotkey_name = Some(name);
                }
            }
        }

        if status.acpi_call_loaded && status.uniwill_loaded && status.hotkey_ready {
            status.ready = true;
            status.message = "所有核心通信驱动均已就绪，EC 硬件直通、平台开关与物理热键已解锁".into();
        } else if status.acpi_call_loaded {
            status.ready = true;
            let mut missing = Vec::new();
            if !status.uniwill_loaded {
                missing.push("uniwill_laptop");
            }
            if !status.hotkey_ready {
                missing.push("物理热键输入设备");
            }
            status.message = format!(
                "acpi_call 核心通信已就绪；但未检测到 {}，部分平台开关或热键事件可能受限",
                missing.join("、")
            );
        } else if status.acpi_call_installed {
            status.ready = false;
            status.message = "已安装 acpi_call 驱动，但内核模块未加载，请点击「安装/加载驱动」".into();
        } else {
            status.ready = false;
            status.message = "未检测到 acpi_call 驱动，无法控制 EC 性能模式与功耗超频".into();
        }

        status
    }

    pub fn load_kernel_modules() {
        if !Path::new(Self::ACPI_CALL_PATH).exists() {
            let _ = Command::new("modprobe").arg("acpi_call").output();
        }
        let uniwill_ready = Path::new("/sys/bus/platform/devices/INOU0000:00/super_key_enable").exists()
            || Path::new("/sys/module/uniwill_laptop").exists();
        if !uniwill_ready {
            let _ = Command::new("modprobe").args(["uniwill-laptop", "force=1"]).output();
        }
    }

    fn command_exists(cmd: &str) -> bool {
        Command::new("which")
            .arg(cmd)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    fn install_acpi_call_package() -> Result<(), String> {
        let candidates: [(&str, &[&str]); 3] = [
            ("apt-get", &["install", "-y", "acpi-call-dkms"]),
            ("pacman", &["-S", "--noconfirm", "acpi_call-dkms"]),
            ("dnf", &["install", "-y", "acpi_call"]),
        ];

        for (pm, args) in candidates {
            if Self::command_exists(pm) {
                println!("[驱动安装] 正在调用 {} 安装 acpi_call...", pm);
                let out = Command::new(pm)
                    .args(args)
                    .output()
                    .map_err(|e| format!("执行 {} 失败: {}", pm, e))?;
                if !out.status.success() {
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    return Err(format!("{} 安装失败: {}", pm, stderr.trim()));
                }
                return Ok(());
            }
        }

        Err("未检测到可用的包管理器 (apt-get / pacman / dnf)，请手动安装 acpi_call 内核模块".into())
    }

    pub fn install_and_setup() -> Result<String, String> {
        println!("[驱动安装] 开始执行 acpi_call 自动化部署流程...");

        let _ = Command::new("modprobe").arg("acpi_call").output();
        if Path::new(Self::ACPI_CALL_PATH).exists() {
            let _ = Command::new("modprobe").args(["uniwill-laptop", "force=1"]).output();
            println!("[驱动安装] modprobe acpi_call 成功，/proc/acpi/call 已就绪");
            return Ok("底层驱动已成功加载并激活！硬件直通已就绪。".into());
        }

        Self::install_acpi_call_package()?;

        let probe_res = Command::new("modprobe")
            .arg("acpi_call")
            .output()
            .map_err(|e| format!("执行 modprobe 失败: {}", e))?;

        if !probe_res.status.success() {
            let stderr = String::from_utf8_lossy(&probe_res.stderr);
            return Err(format!("modprobe 加载 acpi_call 失败: {}", stderr.trim()));
        }

        let _ = Command::new("modprobe").args(["uniwill-laptop", "force=1"]).output();

        if Path::new(Self::ACPI_CALL_PATH).exists() {
            println!("[驱动安装] 部署完毕，/proc/acpi/call 节点已就绪！");
            Ok("acpi_call 与 uniwill-laptop 驱动安装并挂载成功，硬件通道已完全解锁！".into())
        } else {
            Err("模块加载完毕但 /proc/acpi/call 节点未生成，请检查安全启动(Secure Boot)是否开启".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::DriverManager;

    #[test]
    fn detect_cpu_and_status_safe() {
        let status = DriverManager::check_status();
        assert!(!status.hardware_info.cpu_model.is_empty());
        assert_ne!(status.hardware_info.cpu_model, "--");
    }
}
