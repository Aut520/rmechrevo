// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

pub mod registers;

static EC_LOCK: Mutex<()> = Mutex::new(());

pub struct EcInterface {
    acpi_call_path: &'static str,
}

impl EcInterface {
    const ACPI_CALL_PATH: &'static str = "/proc/acpi/call";

    pub fn new() -> Self {
        Self {
            acpi_call_path: Self::ACPI_CALL_PATH,
        }
    }

    pub fn is_available(&self) -> bool {
        Path::new(self.acpi_call_path).exists()
    }

    pub fn lock(&self) -> MutexGuard<'_, ()> {
        EC_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn with_lock<F, T>(&self, f: F) -> T
    where
        F: FnOnce(&EcLocked<'_>) -> T,
    {
        let _guard = self.lock();
        let locked = EcLocked { ec: self };
        f(&locked)
    }

    fn acpi_call_unlocked(&self, call_str: &str) -> Result<String, String> {
        let path = Path::new(self.acpi_call_path);
        if !path.exists() {
            return Err("未挂载 /proc/acpi/call，请先确认 acpi_call 模块已加载".into());
        }

        let payload = if call_str.ends_with('\0') {
            call_str.to_string()
        } else {
            format!("{}\0", call_str)
        };

        {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .open(self.acpi_call_path)
                .map_err(|e| format!("打开 /proc/acpi/call 失败: {}", e))?;
            file.write_all(payload.as_bytes())
                .map_err(|e| format!("写入 /proc/acpi/call 失败: {}", e))?;
        }

        let res = fs::read_to_string(self.acpi_call_path)
            .map_err(|e| format!("读取 /proc/acpi/call 结果失败: {}", e))?;
        let trimmed = res.trim().trim_matches('\0').to_string();
        if trimmed.starts_with("Error:") {
            return Err(format!(
                "ACPI 调用失败 ({}): {}",
                call_str.trim_matches('\0'),
                trimmed
            ));
        }
        Ok(trimmed)
    }

    fn read_unlocked(&self, addr: u16) -> Result<u8, String> {
        let cmd = format!("\\_SB.INOU.ECRR 0x{:04X}", addr);
        let s = self.acpi_call_unlocked(&cmd)?;

        parse_ec_byte(addr, &s)
    }

    fn write_unlocked(&self, addr: u16, val: u8) -> Result<(), String> {
        let cmd = format!("\\_SB.INOU.ECRW 0x{:04X} 0x{:02X}", addr, val);
        let _ = self.acpi_call_unlocked(&cmd)?;
        Ok(())
    }

    pub fn acpi_call_raw(&self, call_str: &str) -> Result<String, String> {
        let _guard = self.lock();
        self.acpi_call_unlocked(call_str)
    }

    pub fn read(&self, addr: u16) -> Result<u8, String> {
        let _guard = self.lock();
        self.read_unlocked(addr)
    }

    pub fn write(&self, addr: u16, val: u8) -> Result<(), String> {
        let _guard = self.lock();
        self.write_unlocked(addr, val)
    }

    pub fn write_batch(&self, writes: &[(u16, u8)]) -> Result<(), String> {
        let _guard = self.lock();
        for &(addr, val) in writes {
            self.write_unlocked(addr, val)?;
        }
        Ok(())
    }

    pub fn read_modify_write(&self, addr: u16, mask: u8, value: u8) -> Result<(), String> {
        let _guard = self.lock();
        let current = self.read_unlocked(addr)?;
        let new_val = (current & mask) | (value & !mask);
        self.write_unlocked(addr, new_val)
    }
}

fn parse_ec_byte(addr: u16, s: &str) -> Result<u8, String> {
    let value = match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => s.parse::<u32>(),
    }
    .map_err(|e| format!("EC 0x{addr:04X} 回读解析失败：{e}"))?;
    // 原厂 ReadEC 取返回整数的低字节；只放宽强冷回读，其他寄存器仍严格校验范围。
    if matches!(addr, registers::ADDR_MAFAN | registers::ADDR_STATUS_BYTE) {
        let byte = value as u8;
        if byte == 0xff {
            return Err(format!("EC 0x{addr:04X} 回读无效：0x{value:02X}"));
        }
        return Ok(byte);
    }
    u8::try_from(value).map_err(|_| format!("EC 0x{addr:04X} 回读超出字节范围：0x{value:X}"))
}

pub struct EcLocked<'a> {
    ec: &'a EcInterface,
}

impl<'a> EcLocked<'a> {
    pub fn read(&self, addr: u16) -> Result<u8, String> {
        self.ec.read_unlocked(addr)
    }

    pub fn write(&self, addr: u16, val: u8) -> Result<(), String> {
        self.ec.write_unlocked(addr, val)
    }

    pub fn acpi_call_raw(&self, call_str: &str) -> Result<String, String> {
        self.ec.acpi_call_unlocked(call_str)
    }
}

impl Default for EcInterface {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_ec_byte, registers::*};

    #[test]
    fn fan_feedback_uses_the_windows_ec_byte_without_widening_other_reads() {
        assert_eq!(parse_ec_byte(ADDR_MAFAN, "0X00000140"), Ok(0x40));
        assert_eq!(parse_ec_byte(ADDR_STATUS_BYTE, "260"), Ok(4));
        assert_eq!(parse_ec_byte(ADDR_STATUS_BYTE, "0x0"), Ok(0));
        assert_eq!(parse_ec_byte(ADDR_TRIGGER, "0xff"), Ok(0xff));
        assert!(parse_ec_byte(ADDR_TRIGGER, "0x104").is_err());
        for bad in [
            "",
            "0xff",
            "0xFFFFFFFF",
            "0xffffffffffffffff",
            "-1",
            "Error:",
        ] {
            assert!(parse_ec_byte(ADDR_STATUS_BYTE, bad).is_err());
        }
    }
}
