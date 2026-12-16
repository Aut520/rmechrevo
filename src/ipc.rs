// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

use crate::acpi_patches::AcpiPatchStatus;
use crate::battery::BatteryInfo;
use crate::drivers::DriverStatus;
use crate::hibernate::HibernateStatus;
use crate::tuning::CustomTuningConfig;
use serde::{Deserialize, Serialize};

pub const IPC_SOCKET_DIR: &str = "/run/rmechrevo";
pub const IPC_SOCKET_PATH: &str = "/run/rmechrevo/daemon.sock";
pub const IPC_MAX_LINE_BYTES: usize = 65536;

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", content = "payload")]
pub enum IpcCommand {
    SetMode { mode: i32 },
    SetFanBoost { enabled: bool },
    SetFnLock { enabled: bool },
    SetWinLock { locked: bool },
    SetTouchpadDisable { disabled: bool },
    SetRgbColor { r: u8, g: u8, b: u8 },
    SetRgbPower { enabled: bool },
    SetRgbBrightness { percent: u8 },
    SetRgbEffect { effect_mode: i32 },
    SetBatteryLimit { mode: i32 },
    SetCustomTuning { config: CustomTuningConfig },
    SetCustomMode { enabled: bool },
    SetSilentTurbo { enabled: bool },
    SetTurboSubMode { sub_mode: i32 },
    SetDgpuRuntimePower { power_on: bool },
    SwitchGpuMode { to_direct: bool },
    InstallDrivers,
    InstallAcpiPatches,
    RollbackAcpiPatches,
    InstallHibernateFix,
    RollbackHibernateFix,
    ExitAndRestoreHardware,
    GetStatus,
    WakeupGui,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload")]
pub enum IpcEvent {
    ModeChanged {
        #[serde(default = "default_true")]
        success: bool,
        mode: i32,
        mode_name: String,
        source: String,
        result: String,
    },
    FanBoostChanged {
        #[serde(default = "default_true")]
        success: bool,
        enabled: bool,
        message: String,
    },
    SilentTurboChanged {
        #[serde(default = "default_true")]
        success: bool,
        enabled: bool,
        message: String,
    },
    TurboSubModeChanged {
        #[serde(default = "default_true")]
        success: bool,
        sub_mode: i32,
        message: String,
    },
    CustomModeChanged {
        #[serde(default = "default_true")]
        success: bool,
        enabled: bool,
        message: String,
    },
    RgbChanged {
        #[serde(default = "default_true")]
        success: bool,
        enabled: bool,
        r: u8,
        g: u8,
        b: u8,
        brightness: u8,
        effect_mode: i32,
        message: String,
    },
    BatteryLimitChanged {
        #[serde(default = "default_true")]
        success: bool,
        mode: i32,
        mode_name: String,
        message: String,
        battery_info: BatteryInfo,
    },
    TuningResult {
        #[serde(default = "default_true")]
        success: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        config: Option<CustomTuningConfig>,
        message: String,
    },
    SwitchChanged {
        #[serde(default = "default_true")]
        success: bool,
        switch_name: String,
        state: bool,
        message: String,
    },
    GpuModeResult {
        #[serde(default = "default_true")]
        success: bool,
        current_mode: String,
        #[serde(default)]
        gpu_mode_code: String,
        #[serde(default)]
        pending_gpu_mode: Option<String>,
        message: String,
    },
    DriverInstallResult {
        success: bool,
        message: String,
        status: DriverStatus,
    },
    AcpiPatchResult {
        success: bool,
        message: String,
        status: AcpiPatchStatus,
    },
    HibernateFixResult {
        success: bool,
        message: String,
        status: HibernateStatus,
    },
    FullStatus {
        mode: i32,
        turbo_sub_mode: i32,
        custom_mode_enabled: bool,
        fan_boost: bool,
        fn_lock: bool,
        win_lock: bool,
        touchpad_disabled: bool,
        rgb_power: bool,
        rgb_r: u8,
        rgb_g: u8,
        rgb_b: u8,
        rgb_brightness: u8,
        rgb_effect_mode: i32,
        battery_limit_mode: i32,
        battery_info: BatteryInfo,
        tuning: CustomTuningConfig,
        gpu_mode: String,
        #[serde(default)]
        gpu_mode_code: String,
        #[serde(default)]
        pending_gpu_mode: Option<String>,
        driver_status: DriverStatus,
        acpi_patch_status: AcpiPatchStatus,
        hibernate_status: HibernateStatus,
    },
    Error {
        action: String,
        message: String,
    },
    ShutdownAck {
        success: bool,
        message: String,
    },
    WakeupRequested,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ipc_get_status_roundtrip() {
        let cmd = IpcCommand::GetStatus;
        let json = serde_json::to_string(&cmd).unwrap();
        let deserialized: IpcCommand = serde_json::from_str(&json).unwrap();
        assert!(matches!(deserialized, IpcCommand::GetStatus));
    }

    #[test]
    fn test_ipc_error_and_shutdown_roundtrip() {
        let ev = IpcEvent::Error {
            action: "SetDgpuRuntimePower".into(),
            message: "denied".into(),
        };
        let json = serde_json::to_string(&ev).unwrap();
        let back: IpcEvent = serde_json::from_str(&json).unwrap();
        assert!(matches!(back, IpcEvent::Error { .. }));

        let ack = IpcEvent::ShutdownAck {
            success: true,
            message: "ok".into(),
        };
        let json2 = serde_json::to_string(&ack).unwrap();
        let back2: IpcEvent = serde_json::from_str(&json2).unwrap();
        assert!(matches!(back2, IpcEvent::ShutdownAck { success: true, .. }));
    }
}
