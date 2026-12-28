// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

use crate::battery::BatteryInfo;
use crate::drivers::DriverStatus;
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
    SetAutomaticMode { mode: Option<i32> },
    GetFanSpeeds,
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
        #[serde(default)]
        turbo_sub_mode: Option<i32>,
        #[serde(default)]
        fan_boost: Option<bool>,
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
        dgpu_power_unknown: bool,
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
    FanSpeeds {
        cpu: Option<u32>,
        gpu: Option<u32>,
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
        #[serde(default)]
        protocol_version: u8,
        #[serde(default)]
        dgpu_power_unknown: bool,
        #[serde(default)]
        sync_warnings: Vec<String>,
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

pub const PROTOCOL_VERSION: u8 = 2;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    #[serde(flatten)]
    pub command: IpcCommand,
}

impl From<IpcCommand> for Request {
    fn from(command: IpcCommand) -> Self {
        Self {
            request_id: None,
            command,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    #[serde(flatten)]
    pub event: IpcEvent,
}

pub fn decode_request(line: &str) -> Result<(Request, String), Response> {
    let value: serde_json::Value =
        serde_json::from_str(line).map_err(|e| Response::error(None, "IPC", e.to_string()))?;
    let id = value
        .get("request_id")
        .and_then(|v| v.as_str())
        .map(str::to_owned);
    let action = value
        .get("action")
        .and_then(|v| v.as_str())
        .unwrap_or("IPC")
        .to_owned();
    if matches!(
        action.as_str(),
        "InstallAcpiPatches"
            | "RollbackAcpiPatches"
            | "InstallHibernateFix"
            | "RollbackHibernateFix"
    ) {
        return Err(Response::error(
            id,
            &action,
            "睡眠与休眠配置已改为手动管理；未更改任何系统配置。".into(),
        ));
    }
    serde_json::from_value(value)
        .map_err(|e| Response::error(id, &action, format!("指令格式错误：{e}")))
        .map(|r| (r, action))
}

impl Response {
    pub fn error(request_id: Option<String>, action: &str, message: String) -> Self {
        Self {
            request_id,
            event: IpcEvent::Error {
                action: action.into(),
                message,
            },
        }
    }

    pub fn line(&self) -> Result<Vec<u8>, serde_json::Error> {
        let mut v = serde_json::to_value(self)?;
        // 老 GUI 的 FullStatus 要求两个必填对象；兼容占位不读取或改写系统配置。
        if self.request_id.is_none() && matches!(self.event, IpcEvent::FullStatus { .. }) {
            add_legacy_placeholders(&mut v["payload"]);
        }
        let mut bytes = serde_json::to_vec(&v)?;
        bytes.push(b'\n');
        Ok(bytes)
    }
}

fn add_legacy_placeholders(payload: &mut serde_json::Value) {
    use serde_json::json;
    let msg = "功能已停用，请手动管理系统配置";
    payload["acpi_patch_status"] = json!({"dsdt_applied":false,"ssdt_sound_applied":false,
        "ssdt_sound_needed":false,"ssdt_d3cold_applied":false,"ssdt_d3cold_needed":false,
        "active_in_kernel":false,"hook_missing":false,"message":msg});
    payload["hibernate_status"] = json!({"kernel_resume_configured":false,"kernel_resume_param":"",
        "swap_uuid":"","swap_device":"","swap_major_minor":"","sys_power_resume":"",
        "nvidia_preserve_vram":false,"nvidia_tmp_on_disk":false,"nvidia_services_ready":false,
        "swap_size_gb":0.0,"ram_size_gb":0.0,"swap_sufficient":false,"zram_priority_conflict":false,
        "dracut_resume_module":false,"all_healthy":false,"summary":msg});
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

    #[test]
    fn legacy_sleep_operations_are_inert() {
        for action in [
            "InstallAcpiPatches",
            "RollbackAcpiPatches",
            "InstallHibernateFix",
            "RollbackHibernateFix",
        ] {
            let raw = serde_json::json!({"action":action,"request_id":"x"});
            let err = decode_request(&raw.to_string()).unwrap_err();
            assert_eq!(err.request_id.as_deref(), Some("x"));
            assert!(
                matches!(err.event,IpcEvent::Error{action:a,message} if a==action && message.contains("未更改"))
            );
        }
    }

    #[test]
    fn old_status_fields_are_inert_placeholders() {
        let mut payload = serde_json::json!({"mode": 2});
        add_legacy_placeholders(&mut payload);
        assert_eq!(payload["mode"], 2);
        let acpi = &payload["acpi_patch_status"];
        let sleep = &payload["hibernate_status"];
        assert_eq!(acpi["active_in_kernel"], false);
        assert_eq!(sleep["all_healthy"], false);
        assert_eq!(sleep["swap_device"], "");
        assert!(acpi["message"].as_str().unwrap().contains("停用"));
        assert!(sleep["summary"].as_str().unwrap().contains("停用"));
    }

    #[test]
    fn request_ids_are_optional_and_survive_roundtrips() {
        let (req, _) = decode_request(r#"{"action":"GetStatus"}"#).unwrap();
        assert!(req.request_id.is_none());
        let req = Request {
            request_id: Some("test-9".into()),
            command: IpcCommand::SetAutomaticMode { mode: None },
        };
        let (decoded, _) = decode_request(&serde_json::to_string(&req).unwrap()).unwrap();
        assert_eq!(decoded.request_id, req.request_id);
        assert!(matches!(
            decoded.command,
            IpcCommand::SetAutomaticMode { mode: None }
        ));
        let reply = Response::error(req.request_id, "SetAutomaticMode", "test".into());
        let value: Response = serde_json::from_slice(&reply.line().unwrap()).unwrap();
        assert_eq!(value.request_id, decoded.request_id);
    }
}
