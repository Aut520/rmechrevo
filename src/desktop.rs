// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

fn entry_value<'a>(file: &'a str, key: &str) -> Option<&'a str> {
    let mut desktop_entry = false;
    for line in file.lines().map(str::trim) {
        if line.starts_with('[') {
            desktop_entry = line == "[Desktop Entry]";
        } else if desktop_entry {
            if let Some((name, value)) = line.split_once('=') {
                if name.trim() == key {
                    return Some(value.trim());
                }
            }
        }
    }
    None
}

fn startup_path() -> Result<PathBuf, String> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .ok_or("找不到用户配置目录")?;
    Ok(config.join("autostart/rmechrevo.desktop"))
}

#[tauri::command]
pub fn startup_state() -> Result<String, String> {
    startup_state_at(&startup_path()?)
}

fn startup_state_at(path: &Path) -> Result<String, String> {
    let file = match fs::read_to_string(path) {
        Ok(data) => data,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok("off".into()),
        Err(err) => return Err(err.to_string()),
    };
    if entry_value(&file, "X-RMechrevo-Managed") != Some("true") {
        return Err("已有外部管理的启动项，请在桌面启动设置中管理".into());
    }
    let option = if entry_value(&file, "Hidden") == Some("true")
        || entry_value(&file, "X-GNOME-Autostart-enabled") == Some("false")
    {
        "off"
    } else if entry_value(&file, "Exec").is_some_and(|exec| exec.split_whitespace().any(|arg| arg == "--hidden")) {
        "tray"
    } else {
        "window"
    };
    Ok(option.into())
}

#[tauri::command]
pub fn configure_startup(mode: String) -> Result<String, String> {
    configure_startup_at(&startup_path()?, &mode)
}

fn configure_startup_at(path: &Path, mode: &str) -> Result<String, String> {
    if !matches!(mode, "off" | "window" | "tray") {
        return Err("启动方式无效".into());
    }
    if startup_state_at(path)? == mode {
        return Ok(mode.into());
    }
    let dir = path.parent().ok_or("找不到启动目录")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let arg = if mode == "tray" { " --hidden" } else { "" };
    let hidden = mode == "off";
    let enabled = !hidden;
    let data = format!(
        "[Desktop Entry]\nType=Application\nName=RMechrevo\nIcon=rmechrevo\nExec=/usr/bin/rmechrevo{arg}\nTryExec=/usr/bin/rmechrevo\nTerminal=false\nHidden={hidden}\nX-GNOME-Autostart-enabled={enabled}\nX-RMechrevo-Managed=true\n"
    );
    let tmp = dir.join(format!(".rmechrevo-{}.tmp", std::process::id()));
    fs::write(&tmp, data)
        .and_then(|_| fs::rename(tmp, path))
        .map_err(|e| e.to_string())?;
    let actual = startup_state_at(path)?;
    if actual != mode {
        return Err("启动设置写入后校验失败，请重试".into());
    }
    Ok(actual)
}

#[cfg(test)]
mod startup_tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn fixture() -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::env::temp_dir().join(format!(
            "rmechrevo-startup-{}-{}",
            std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)
        )).join("autostart/rmechrevo.desktop")
    }

    #[test]
    fn startup_modes_are_persisted_and_read_back() {
        let path = fixture();
        assert_eq!(startup_state_at(&path).unwrap(), "off");
        for mode in ["tray", "window", "off", "window", "tray"] {
            assert_eq!(configure_startup_at(&path, mode).unwrap(), mode);
            assert_eq!(startup_state_at(&path).unwrap(), mode);
            let file = fs::read_to_string(&path).unwrap();
            assert_eq!(entry_value(&file, "Hidden"), Some(if mode == "off" { "true" } else { "false" }));
            assert_eq!(entry_value(&file, "Exec"), Some(if mode == "tray" { "/usr/bin/rmechrevo --hidden" } else { "/usr/bin/rmechrevo" }));
        }
    }

    #[test]
    fn external_and_invalid_startup_settings_are_not_overwritten() {
        let path = fixture();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let original = "[Desktop Entry]\nType=Application\nExec=external-app\n";
        fs::write(&path, original).unwrap();
        assert!(configure_startup_at(&path, "tray").unwrap_err().contains("外部管理"));
        assert!(configure_startup_at(&path, "invalid").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
    }

    #[test]
    fn startup_parser_ignores_other_groups_and_hidden_comments() {
        let path = fixture();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "[Desktop Entry]\nX-RMechrevo-Managed=true\nExec=/usr/bin/rmechrevo\nComment=launch --hidden elsewhere\n[Desktop Action tray]\nExec=/usr/bin/rmechrevo --hidden\nHidden=true\n").unwrap();
        assert_eq!(startup_state_at(&path).unwrap(), "window");
        fs::write(&path, "[Desktop Entry]\nX-RMechrevo-Managed=true\nExec=/usr/bin/rmechrevo\nX-GNOME-Autostart-enabled=false\n").unwrap();
        assert_eq!(startup_state_at(&path).unwrap(), "off");
    }
}

#[tauri::command]
pub async fn matching_program(names: Vec<String>) -> Result<Option<String>, String> {
    let uid = unsafe { libc::geteuid() };
    let mut best = None;
    for entry in fs::read_dir("/proc").map_err(|e| e.to_string())?.flatten() {
        if !entry
            .file_name()
            .as_encoded_bytes()
            .iter()
            .all(u8::is_ascii_digit)
        {
            continue;
        }
        if !entry.metadata().is_ok_and(|metadata| metadata.uid() == uid) {
            continue;
        }
        let Ok(exe) = fs::read_link(entry.path().join("exe")) else {
            continue;
        };
        let Some(name) = exe.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if let Some(index) = names.iter().position(|n| n == name) {
            best = Some(index.min(best.unwrap_or(index)));
            if index == 0 {
                break;
            }
        }
    }
    Ok(best.map(|index| names[index].clone()))
}
