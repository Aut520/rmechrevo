// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

use std::fs::{self, OpenOptions};
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use crate::ec::{EcInterface, registers::*};

const EVIOCGKEYCODE_V2: libc::c_ulong = 0x8028_4504;
const EVIOCSKEYCODE_V2: libc::c_ulong = 0x4028_4504;
const INPUT_KEYMAP_BY_INDEX: u8 = 1;
const KEY_RESERVED: u32 = 0;
const KEY_LEFTMETA: u32 = 125;
const KEY_RIGHTMETA: u32 = 126;

#[repr(C)]
#[derive(Clone, Copy)]
struct InputKeymapEntry {
    flags: u8,
    len: u8,
    index: u16,
    keycode: u32,
    scancode: [u8; 32],
}

impl InputKeymapEntry {
    fn zeroed() -> Self {
        Self {
            flags: 0,
            len: 0,
            index: 0,
            keycode: 0,
            scancode: [0u8; 32],
        }
    }
}

#[derive(Clone)]
struct SavedKeyMapping {
    dev_path: String,
    len: u8,
    scancode: [u8; 32],
    orig_keycode: u32,
}

static SAVED_WIN_MAPPINGS: OnceLock<Mutex<Vec<SavedKeyMapping>>> = OnceLock::new();

fn saved_mappings() -> &'static Mutex<Vec<SavedKeyMapping>> {
    SAVED_WIN_MAPPINGS.get_or_init(|| Mutex::new(Vec::new()))
}

pub struct LaptopSwitches;

impl LaptopSwitches {
    const BASE_PATH: &'static str = "/sys/bus/platform/devices/INOU0000:00";
    const I2C_DEVICES_DIR: &'static str = "/sys/bus/i2c/devices";
    const I2C_HID_DRIVER_DIR: &'static str = "/sys/bus/i2c/drivers/i2c_hid_acpi";

    pub fn is_available() -> bool {
        EcInterface::new().is_available() || Path::new(Self::BASE_PATH).exists()
    }

    fn find_i2c_touchpad_devices() -> Vec<String> {
        let mut devices = Vec::new();
        if let Ok(entries) = fs::read_dir(Self::I2C_DEVICES_DIR) {
            for entry in entries.flatten() {
                let fname = entry.file_name().to_string_lossy().to_string();
                let upper = fname.to_ascii_uppercase();
                if upper.contains("UNIW") || upper.contains("ELAN") || upper.contains("SYNA") || upper.contains("MSFT") {
                    if fname.starts_with("i2c-") {
                        devices.push(fname);
                    }
                }
            }
        }
        devices
    }

    fn find_keyboard_evdev_paths() -> Vec<String> {
        let mut paths = Vec::new();
        if let Ok(entries) = fs::read_dir("/sys/class/input") {
            for entry in entries.flatten() {
                let fname = entry.file_name().to_string_lossy().to_string();
                if !fname.starts_with("event") {
                    continue;
                }
                let name_path = entry.path().join("device/name");
                let Ok(name) = fs::read_to_string(&name_path) else {
                    continue;
                };
                let lower = name.trim().to_ascii_lowercase();
                if lower.contains("virtual")
                    || lower.contains("power")
                    || lower.contains("sleep")
                    || lower.contains("video")
                    || lower.contains("hotkey")
                    || lower.contains("mouse")
                    || lower.contains("touchpad")
                    || lower.contains("consumer")
                    || lower.contains("system control")
                {
                    continue;
                }
                if lower.contains("keyboard") || lower.contains("kb") || lower.contains("translated") {
                    let dev_path = format!("/dev/input/{}", fname);
                    if Path::new(&dev_path).exists() {
                        paths.push(dev_path);
                    }
                }
            }
        }
        paths.sort();
        paths
    }

    fn set_scancode_keycode(fd: libc::c_int, len: u8, scancode: [u8; 32], keycode: u32) -> bool {
        let mut entry = InputKeymapEntry {
            flags: 0,
            len,
            index: 0,
            keycode,
            scancode,
        };
        unsafe { libc::ioctl(fd, EVIOCSKEYCODE_V2 as _, &mut entry) == 0 }
    }

    fn get_scancode_keycode(fd: libc::c_int, scancode_u32: u32) -> Option<(u8, [u8; 32], u32)> {
        let mut entry = InputKeymapEntry::zeroed();
        entry.len = 4;
        let bytes = scancode_u32.to_ne_bytes();
        entry.scancode[0..4].copy_from_slice(&bytes);
        let ret = unsafe { libc::ioctl(fd, EVIOCGKEYCODE_V2 as _, &mut entry) };
        if ret == 0 {
            Some((entry.len, entry.scancode, entry.keycode))
        } else {
            None
        }
    }

    fn lock_evdev_win_keys() -> Result<usize, String> {
        let kb_paths = Self::find_keyboard_evdev_paths();
        let mut locked_count = 0usize;
        let mut saved = saved_mappings().lock().unwrap_or_else(|e| e.into_inner());

        for dev_path in kb_paths {
            let Ok(file) = OpenOptions::new().read(true).write(true).open(&dev_path) else {
                continue;
            };
            let fd = file.as_raw_fd();
            let mut found_in_device = false;

            for idx in 0..512u16 {
                let mut entry = InputKeymapEntry::zeroed();
                entry.flags = INPUT_KEYMAP_BY_INDEX;
                entry.index = idx;
                let ret = unsafe { libc::ioctl(fd, EVIOCGKEYCODE_V2 as _, &mut entry) };
                if ret != 0 {
                    break;
                }
                if entry.keycode == KEY_LEFTMETA || entry.keycode == KEY_RIGHTMETA {
                    let orig_keycode = entry.keycode;
                    if Self::set_scancode_keycode(fd, entry.len, entry.scancode, KEY_RESERVED) {
                        if !saved.iter().any(|m| m.dev_path == dev_path && m.len == entry.len && m.scancode == entry.scancode) {
                            saved.push(SavedKeyMapping {
                                dev_path: dev_path.clone(),
                                len: entry.len,
                                scancode: entry.scancode,
                                orig_keycode,
                            });
                        }
                        locked_count += 1;
                        found_in_device = true;
                    }
                }
            }

            if !found_in_device {
                for &(sc, expected_kc) in &[
                    (0x0000_00DBu32, KEY_LEFTMETA),
                    (0x0000_00DCu32, KEY_RIGHTMETA),
                    (0x0007_00E3u32, KEY_LEFTMETA),
                    (0x0007_00E7u32, KEY_RIGHTMETA),
                ] {
                    if let Some((len, sc_bytes, cur_kc)) = Self::get_scancode_keycode(fd, sc) {
                        if cur_kc == expected_kc || cur_kc == KEY_RESERVED {
                            if cur_kc == expected_kc
                                && Self::set_scancode_keycode(fd, len, sc_bytes, KEY_RESERVED)
                            {
                                if !saved.iter().any(|m| m.dev_path == dev_path && m.len == len && m.scancode == sc_bytes) {
                                    saved.push(SavedKeyMapping {
                                        dev_path: dev_path.clone(),
                                        len,
                                        scancode: sc_bytes,
                                        orig_keycode: expected_kc,
                                    });
                                }
                                locked_count += 1;
                            } else if cur_kc == KEY_RESERVED {
                                locked_count += 1;
                            }
                        }
                    }
                }
            }
        }

        if locked_count > 0 || !saved.is_empty() {
            Ok(locked_count)
        } else {
            Err("未找到可锁定 Win 键的键盘输入设备".into())
        }
    }

    fn unlock_evdev_win_keys() -> Result<usize, String> {
        let mut unlocked_count = 0usize;
        let mut saved = saved_mappings().lock().unwrap_or_else(|e| e.into_inner());

        for m in saved.drain(..) {
            if let Ok(file) = OpenOptions::new().read(true).write(true).open(&m.dev_path) {
                if Self::set_scancode_keycode(file.as_raw_fd(), m.len, m.scancode, m.orig_keycode) {
                    unlocked_count += 1;
                }
            }
        }

        for dev_path in Self::find_keyboard_evdev_paths() {
            let Ok(file) = OpenOptions::new().read(true).write(true).open(&dev_path) else {
                continue;
            };
            let fd = file.as_raw_fd();
            for &(sc, restore_kc) in &[
                (0x0000_00DBu32, KEY_LEFTMETA),
                (0x0000_00DCu32, KEY_RIGHTMETA),
                (0x0007_00E3u32, KEY_LEFTMETA),
                (0x0007_00E7u32, KEY_RIGHTMETA),
            ] {
                if let Some((len, sc_bytes, cur_kc)) = Self::get_scancode_keycode(fd, sc) {
                    if cur_kc == KEY_RESERVED && Self::set_scancode_keycode(fd, len, sc_bytes, restore_kc) {
                        unlocked_count += 1;
                    }
                }
            }
        }

        Ok(unlocked_count)
    }

    fn is_evdev_win_locked() -> bool {
        if let Ok(saved) = saved_mappings().lock() {
            if !saved.is_empty() {
                return true;
            }
        }
        for dev_path in Self::find_keyboard_evdev_paths() {
            let Ok(file) = OpenOptions::new().read(true).open(&dev_path) else {
                continue;
            };
            let fd = file.as_raw_fd();
            for &sc in &[0x0000_00DBu32, 0x0007_00E3u32] {
                if let Some((_, _, cur_kc)) = Self::get_scancode_keycode(fd, sc) {
                    if cur_kc == KEY_RESERVED {
                        return true;
                    }
                }
            }
        }
        false
    }

    pub fn get_fn_lock() -> bool {
        let ec = EcInterface::new();
        if let Ok(val) = ec.read(ADDR_FN_LOCK) {
            return (val & 0x10) != 0;
        }
        fs::read_to_string(format!("{}/fn_lock", Self::BASE_PATH))
            .map(|s| s.trim() == "1")
            .unwrap_or(false)
    }

    pub fn set_fn_lock(enabled: bool) -> Result<(), String> {
        let sysfs_path = format!("{}/fn_lock", Self::BASE_PATH);
        let sysfs_ok = Path::new(&sysfs_path).exists()
            && fs::write(&sysfs_path, if enabled { "1" } else { "0" }).is_ok();

        let ec = EcInterface::new();
        let ec_res = ec.with_lock(|locked_ec| -> Result<(), String> {
            let cur = locked_ec.read(ADDR_FN_LOCK)?;
            let new_val = if enabled { cur | 0x10 } else { cur & !0x10 };
            locked_ec.write(ADDR_FN_LOCK, new_val)
        });

        if !sysfs_ok {
            ec_res?;
        }
        Ok(())
    }

    pub fn get_win_lock() -> bool {
        if Self::is_evdev_win_locked() {
            return true;
        }
        let ec = EcInterface::new();
        if let Ok(val) = ec.read(ADDR_STATUS_BYTE) {
            if (val & FLAG_STATUS_WINLOCK) != 0 {
                return true;
            }
        }
        fs::read_to_string(format!("{}/super_key_enable", Self::BASE_PATH))
            .map(|s| s.trim() == "0")
            .unwrap_or(false)
    }

    pub fn set_win_lock(locked: bool) -> Result<(), String> {
        let ec = EcInterface::new();
        if ec.is_available() {
            let _ = ec.with_lock(|locked_ec| -> Result<(), String> {
                if let Ok(sup1) = locked_ec.read(ADDR_SUPPORT_BYTE1) {
                    if (sup1 & FLAG_SUPPORT_WINLOCK) == 0 {
                        let _ = locked_ec.write(ADDR_SUPPORT_BYTE1, sup1 | FLAG_SUPPORT_WINLOCK);
                    }
                }
                Ok(())
            });
        }

        let sysfs_path = format!("{}/super_key_enable", Self::BASE_PATH);
        if Path::new(&sysfs_path).exists() {
            let _ = fs::write(&sysfs_path, if locked { "0\n" } else { "1\n" });
        } else if ec.is_available() {
            let _ = ec.with_lock(|locked_ec| -> Result<(), String> {
                if let Ok(cur_val) = locked_ec.read(ADDR_STATUS_BYTE) {
                    let hw_locked = (cur_val & FLAG_STATUS_WINLOCK) != 0;
                    if hw_locked != locked {
                        if let Ok(cur_67) = locked_ec.read(ADDR_TRIGGER_BYTE) {
                            let val_67 = (cur_67 & !FLAG_RGB_TRIGGER) | FLAG_WINLOCK_TRIGGER;
                            let _ = locked_ec.write(ADDR_TRIGGER_BYTE, val_67);
                        }
                    }
                }
                Ok(())
            });
        }

        let evdev_res = if locked {
            Self::lock_evdev_win_keys()
        } else {
            Self::unlock_evdev_win_keys()
        };

        let hw_confirmed = ec
            .read(ADDR_STATUS_BYTE)
            .map(|v| ((v & FLAG_STATUS_WINLOCK) != 0) == locked)
            .unwrap_or(false);

        if evdev_res.is_err() && !hw_confirmed {
            evdev_res?;
        }

        crate::log_debug!("[硬件开关] Win 键锁定状态设定完毕: locked={}", locked);
        Ok(())
    }

    pub fn force_unlock_win_key() -> Result<(), String> {
        Self::set_win_lock(false)
    }

    pub fn get_touchpad_disabled() -> bool {
        let driver_dir = Path::new(Self::I2C_HID_DRIVER_DIR);
        let i2c_devs = Self::find_i2c_touchpad_devices();
        if driver_dir.exists() && !i2c_devs.is_empty() {
            return i2c_devs.iter().all(|dev| !driver_dir.join(dev).exists());
        }

        let ec = EcInterface::new();
        if let Ok(val) = ec.read(ADDR_TOUCHPAD) {
            return (val & 0x40) != 0;
        }

        if let Ok(s) = fs::read_to_string(format!("{}/touchpad_toggle_enable", Self::BASE_PATH)) {
            return s.trim() == "0";
        }

        false
    }

    pub fn set_touchpad_disabled(disabled: bool) -> Result<(), String> {
        let sysfs_path = format!("{}/touchpad_toggle_enable", Self::BASE_PATH);
        let val_str = if disabled { "0" } else { "1" };
        let sysfs_ok = Path::new(&sysfs_path).exists()
            && fs::write(&sysfs_path, val_str).is_ok();

        let ec = EcInterface::new();
        let ec_res = if ec.is_available() {
            ec.with_lock(|locked_ec| -> Result<(), String> {
                let cur = locked_ec.read(ADDR_TOUCHPAD)?;
                let target = if disabled {
                    cur | 0x40
                } else {
                    cur & !0x40
                };
                if cur != target {
                    locked_ec.write(ADDR_TOUCHPAD, target)?;
                }
                Ok(())
            })
        } else {
            Err("未挂载 /proc/acpi/call".into())
        };

        let driver_dir = Path::new(Self::I2C_HID_DRIVER_DIR);
        let i2c_devs = Self::find_i2c_touchpad_devices();
        let mut i2c_ok = false;
        let mut i2c_err: Option<String> = None;
        if driver_dir.exists() && !i2c_devs.is_empty() {
            for dev in &i2c_devs {
                let bound = driver_dir.join(dev).exists();
                if disabled && bound {
                    match fs::write(driver_dir.join("unbind"), dev.as_bytes()) {
                        Ok(_) => i2c_ok = true,
                        Err(e) => i2c_err = Some(format!("解绑触控板 {} 失败: {}", dev, e)),
                    }
                } else if !disabled && !bound {
                    match fs::write(driver_dir.join("bind"), dev.as_bytes()) {
                        Ok(_) => i2c_ok = true,
                        Err(e) => i2c_err = Some(format!("绑定触控板 {} 失败: {}", dev, e)),
                    }
                } else {
                    i2c_ok = true;
                }
            }
        }

        if let Some(err) = i2c_err {
            if !i2c_ok {
                return Err(err);
            }
        }
        if !i2c_ok && !sysfs_ok {
            ec_res?;
        }

        crate::log_debug!("[触控板] 成功设置触控板状态: disabled={}", disabled);
        Ok(())
    }
}
