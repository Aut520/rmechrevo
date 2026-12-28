// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

use crate::battery::BatteryManager;
use crate::ipc::{IPC_SOCKET_PATH, IpcCommand, IpcEvent, PROTOCOL_VERSION, Request, Response};
use crate::sensors::HardwareSensors;
use crate::tray::{Action, Status, Tray};
use crate::tuning::CustomTuningConfig;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use tauri::{Emitter, Manager, State};

const HIDDEN_TRAY_RETRIES: usize = 10;
const HIDDEN_TRAY_RETRY_INTERVAL: Duration = Duration::from_millis(500);
const TRAY_RECOVERY_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Debug, PartialEq, Eq)]
enum CloseDisposition {
    HideToTray,
    CloseApplication,
}

fn close_disposition(tray_available: bool) -> CloseDisposition {
    if tray_available {
        CloseDisposition::HideToTray
    } else {
        CloseDisposition::CloseApplication
    }
}

fn should_show_main_window(hidden_start: bool, tray_available: bool) -> bool {
    !hidden_start || !tray_available
}

const RGB_PRESETS: &[(u8, u8, u8)] = &[
    (255, 255, 255),
    (255, 0, 0),
    (0, 255, 0),
    (0, 0, 255),
    (0, 255, 255),
    (180, 0, 255),
    (255, 204, 0),
    (255, 102, 0),
];

#[derive(Clone, Serialize, Deserialize)]
pub struct TelemetryPayload {
    pub cpu_temp: Option<f32>,
    pub gpu_temp: Option<f32>,
    pub fan_cpu_rpm: Option<u32>,
    pub fan_gpu_rpm: Option<u32>,
}

type ShutdownResult = Result<(), String>;

#[derive(Clone, Default)]
struct AppIpcState {
    sender: Arc<Mutex<Option<SyncSender<Request>>>>,
    shutdown: Arc<Mutex<Option<mpsc::Sender<ShutdownResult>>>>,
    tray_ready: Arc<AtomicBool>,
    frontend_ready: Arc<AtomicBool>,
}

impl AppIpcState {
    fn send(&self, request: impl Into<Request>) -> Result<(), String> {
        self.sender
            .lock()
            .unwrap()
            .as_ref()
            .ok_or("守护服务未连接")?
            .try_send(request.into())
            .map_err(|e| format!("发送指令失败: {e}"))
    }
    fn connected(&self) -> bool {
        self.sender.lock().unwrap().is_some()
    }
    fn shutdown_result(&self, result: ShutdownResult) {
        if let Some(waiter) = self.shutdown.lock().unwrap().take() {
            let _ = waiter.send(result);
        }
    }
}

fn show_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn report_error(app: &tauri::AppHandle, message: String) {
    crate::log_error!("[GUI] {message}");
    show_window(app);
    let _ = app.emit("ipc-event", Response::error(None, "Tray", message));
}

fn request_daemon_shutdown_and_exit(app: tauri::AppHandle, state: AppIpcState) {
    let (tx, rx) = mpsc::channel();
    {
        let mut waiter = state.shutdown.lock().unwrap();
        if waiter.is_some() {
            return;
        }
        *waiter = Some(tx);
    }
    thread::spawn(move || {
        let result = state
            .send(IpcCommand::ExitAndRestoreHardware)
            .and_then(|_| {
                rx.recv_timeout(Duration::from_secs(180))
                    .unwrap_or_else(|_| Err("未收到硬件还原回执，请检查服务状态".into()))
            });
        if let Err(err) = result {
            state.shutdown.lock().unwrap().take();
            report_error(&app, err);
        } else {
            app.exit(0);
        }
    });
}

fn require_bool(payload: &serde_json::Value, key: &str) -> Result<bool, String> {
    payload
        .get(key)
        .and_then(|v| v.as_bool())
        .ok_or_else(|| format!("缺少或无效的布尔参数: {}", key))
}

fn require_i32_range(
    payload: &serde_json::Value,
    key: &str,
    min: i32,
    max: i32,
) -> Result<i32, String> {
    let raw = payload
        .get(key)
        .and_then(|v| v.as_i64())
        .ok_or_else(|| format!("缺少或无效的整数参数: {}", key))?;
    let val = i32::try_from(raw).map_err(|_| format!("参数 {} 超出 i32 范围", key))?;
    if !(min..=max).contains(&val) {
        return Err(format!(
            "参数 {} 超出有效范围 ({}..={}): {}",
            key, min, max, val
        ));
    }
    Ok(val)
}

fn require_u8_range(
    payload: &serde_json::Value,
    key: &str,
    min: u8,
    max: u8,
) -> Result<u8, String> {
    let raw = payload
        .get(key)
        .and_then(|v| v.as_u64())
        .ok_or_else(|| format!("缺少或无效的无符号整数参数: {}", key))?;
    let val = u8::try_from(raw).map_err(|_| format!("参数 {} 超出 u8 范围", key))?;
    if !(min..=max).contains(&val) {
        return Err(format!(
            "参数 {} 超出有效范围 ({}..={}): {}",
            key, min, max, val
        ));
    }
    Ok(val)
}

#[tauri::command]
fn send_command(
    action: String,
    payload: serde_json::Value,
    request_id: Option<String>,
    state: State<'_, AppIpcState>,
) -> Result<(), String> {
    let cmd = match action.as_str() {
        "SetMode" => {
            let mode = require_i32_range(&payload, "mode", 0, 3)?;
            IpcCommand::SetMode { mode }
        }
        "SetFanBoost" => {
            let enabled = require_bool(&payload, "enabled")?;
            IpcCommand::SetFanBoost { enabled }
        }
        "SetFnLock" => {
            let enabled = require_bool(&payload, "enabled")?;
            IpcCommand::SetFnLock { enabled }
        }
        "SetWinLock" => {
            let locked = require_bool(&payload, "locked")?;
            IpcCommand::SetWinLock { locked }
        }
        "SetTouchpadDisable" => {
            let disabled = require_bool(&payload, "disabled")?;
            IpcCommand::SetTouchpadDisable { disabled }
        }
        "SetRgbPower" => {
            let enabled = require_bool(&payload, "enabled")?;
            IpcCommand::SetRgbPower { enabled }
        }
        "SetRgbBrightness" => {
            let percent = require_u8_range(&payload, "percent", 0, 100)?;
            IpcCommand::SetRgbBrightness { percent }
        }
        "SetRgbColor" => {
            let (r, g, b) = if payload.get("r").is_some()
                || payload.get("g").is_some()
                || payload.get("b").is_some()
            {
                let r = require_u8_range(&payload, "r", 0, 255)?;
                let g = require_u8_range(&payload, "g", 0, 255)?;
                let b = require_u8_range(&payload, "b", 0, 255)?;
                (r, g, b)
            } else {
                let raw_idx = payload
                    .get("index")
                    .and_then(|v| v.as_u64())
                    .ok_or_else(|| "缺少 RGB 颜色 (r/g/b) 或预设索引 (index)".to_string())?;
                let idx = usize::try_from(raw_idx).map_err(|_| "RGB 预设索引无效".to_string())?;
                RGB_PRESETS
                    .get(idx)
                    .copied()
                    .ok_or_else(|| format!("RGB 预设索引越界: {}", idx))?
            };
            IpcCommand::SetRgbColor { r, g, b }
        }
        "SetRgbEffect" => {
            let effect_mode = require_i32_range(&payload, "effect_mode", 0, 2)?;
            IpcCommand::SetRgbEffect { effect_mode }
        }
        "SetBatteryLimit" => {
            let mode = require_i32_range(&payload, "mode", 0, 2)?;
            IpcCommand::SetBatteryLimit { mode }
        }
        "SetCustomTuning" => {
            let config_val = payload
                .get("config")
                .ok_or_else(|| "缺少调优配置参数".to_string())?;
            let config = serde_json::from_value::<CustomTuningConfig>(config_val.clone())
                .map_err(|e| format!("解析调优配置失败: {}", e))?;
            IpcCommand::SetCustomTuning { config }
        }
        "SetCustomMode" => {
            let enabled = require_bool(&payload, "enabled")?;
            IpcCommand::SetCustomMode { enabled }
        }
        "SwitchGpuMode" => {
            let to_direct = require_bool(&payload, "to_direct")?;
            IpcCommand::SwitchGpuMode { to_direct }
        }
        "SetSilentTurbo" => {
            let enabled = require_bool(&payload, "enabled")?;
            IpcCommand::SetSilentTurbo { enabled }
        }
        "SetTurboSubMode" => {
            let sub_mode = require_i32_range(&payload, "sub_mode", 0, 1)?;
            IpcCommand::SetTurboSubMode { sub_mode }
        }
        "SetDgpuRuntimePower" => {
            let power_on = require_bool(&payload, "power_on")?;
            IpcCommand::SetDgpuRuntimePower { power_on }
        }
        "InstallDrivers" => IpcCommand::InstallDrivers,
        "SetAutomaticMode" => {
            let mode = match payload.get("mode") {
                Some(serde_json::Value::Null) => None,
                _ => Some(require_i32_range(&payload, "mode", 0, 3)?),
            };
            IpcCommand::SetAutomaticMode { mode }
        }
        "ExitAndRestoreHardware" => IpcCommand::ExitAndRestoreHardware,
        "GetStatus" => IpcCommand::GetStatus,
        "WakeupGui" => IpcCommand::WakeupGui,
        other => return Err(format!("未知操作指令: {}", other)),
    };

    state.send(Request {
        request_id,
        command: cmd,
    })
}

#[tauri::command]
fn hide_window(app_handle: tauri::AppHandle) -> Result<(), String> {
    if let Some(window) = app_handle.get_webview_window("main") {
        match close_disposition(
            app_handle
                .state::<AppIpcState>()
                .tray_ready
                .load(Ordering::Acquire),
        ) {
            CloseDisposition::HideToTray => window.hide().map_err(|e| e.to_string())?,
            CloseDisposition::CloseApplication => app_handle.exit(0),
        }
    }
    Ok(())
}

#[tauri::command]
fn minimize_window(app_handle: tauri::AppHandle) -> Result<(), String> {
    if let Some(window) = app_handle.get_webview_window("main") {
        window.minimize().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn toggle_maximize(app_handle: tauri::AppHandle) -> Result<bool, String> {
    if let Some(window) = app_handle.get_webview_window("main") {
        let is_max = window.is_maximized().map_err(|e| e.to_string())?;
        if is_max {
            window.unmaximize().map_err(|e| e.to_string())?;
            Ok(false)
        } else {
            window.maximize().map_err(|e| e.to_string())?;
            Ok(true)
        }
    } else {
        Ok(false)
    }
}

#[tauri::command]
fn check_ipc_connected(state: State<'_, AppIpcState>) -> bool {
    state.frontend_ready.store(true, Ordering::Release);
    state.connected()
}

pub fn run_gui_app() -> Result<(), Box<dyn std::error::Error>> {
    unsafe {
        if std::env::var("WEBKIT_FORCE_COMPOSITING_MODE").is_err() {
            std::env::set_var("WEBKIT_FORCE_COMPOSITING_MODE", "1");
        }
        if std::env::var("WEBKIT_HARDWARE_ACCELERATION_POLICY").is_err() {
            std::env::set_var("WEBKIT_HARDWARE_ACCELERATION_POLICY", "always");
        }
        if std::env::var("WEBKIT_DISABLE_COMPOSITING_MODE").is_err() {
            std::env::set_var("WEBKIT_DISABLE_COMPOSITING_MODE", "0");
        }
    }

    crate::logger::init_log_level();
    crate::log_info!("[GUI] 控制中心启动");

    let state = AppIpcState::default();
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .manage(state.clone())
        .invoke_handler(tauri::generate_handler![
            send_command,
            hide_window,
            minimize_window,
            toggle_maximize,
            check_ipc_connected,
            crate::desktop::startup_state,
            crate::desktop::configure_startup
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if close_disposition(
                    window
                        .state::<AppIpcState>()
                        .tray_ready
                        .load(Ordering::Acquire),
                ) == CloseDisposition::HideToTray
                {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .setup(move |app| {
            let app_handle = app.handle().clone();

            if let Some(window) = app.get_webview_window("main") {
                if let Ok(Some(monitor)) = window.primary_monitor() {
                    let screen_size = monitor.size();
                    let scale_factor = monitor.scale_factor();
                    let logical_width = (screen_size.width as f64 / scale_factor) as u32;
                    let logical_height = (screen_size.height as f64 / scale_factor) as u32;

                    let target_w = (logical_width as f64 * 0.62).round() as u32;
                    let target_h = (logical_height as f64 * 0.72).round() as u32;

                    let w = target_w
                        .clamp(1160, 1440)
                        .min(logical_width.saturating_sub(32).max(960));
                    let h = target_h
                        .clamp(740, 960)
                        .min(logical_height.saturating_sub(56).max(620));

                    let _ = window.set_size(tauri::LogicalSize::new(w, h));
                    let _ = window.center();
                }
            }

            let hidden = std::env::args().any(|a| a == "--hidden");
            if !hidden {
                show_window(&app_handle);
            }
            let image = tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png"))?;
            let icon = ksni::Icon {
                width: image.width() as i32,
                height: image.height() as i32,
                data: image
                    .rgba()
                    .chunks_exact(4)
                    .flat_map(|p| [p[3], p[0], p[1], p[2]])
                    .collect(),
            };
            let (actions, rx) = mpsc::channel();
            start_tray(
                app_handle.clone(),
                state.clone(),
                hidden,
                icon,
                actions.clone(),
                rx,
            );
            start_telemetry(app_handle.clone(), state.clone());
            thread::spawn(move || ipc_loop(app_handle, state, actions));
            Ok(())
        })
        .run(tauri::generate_context!())?;
    Ok(())
}

#[cfg(test)]
mod startup_tray_tests {
    use super::{CloseDisposition, close_disposition, should_show_main_window};

    #[test]
    fn close_without_a_tray_exits_instead_of_minimizing() {
        assert_eq!(close_disposition(false), CloseDisposition::CloseApplication);
        assert_eq!(close_disposition(true), CloseDisposition::HideToTray);
    }

    #[test]
    fn hidden_startup_only_stays_hidden_when_tray_is_ready() {
        assert!(!should_show_main_window(true, true));
        assert!(should_show_main_window(true, false));
        assert!(should_show_main_window(false, true));
        assert!(should_show_main_window(false, false));
    }
}

fn start_tray(
    app: tauri::AppHandle,
    state: AppIpcState,
    hidden: bool,
    icon: ksni::Icon,
    actions: mpsc::Sender<Action>,
    rx: mpsc::Receiver<Action>,
) {
    thread::spawn(move || {
        let mut tray = Tray {
            actions,
            status: Status::default(),
            available: state.tray_ready.clone(),
            icon,
        };
        let mut attempt = 0;
        let handle = loop {
            match tray.register() {
                Ok(handle) => break handle,
                Err(e) => {
                    attempt += 1;
                    if attempt == 1 {
                        crate::log_info!("托盘尚未就绪: {e}");
                    }
                    if attempt == HIDDEN_TRAY_RETRIES && hidden {
                        show_window(&app);
                    }
                    thread::sleep(if attempt <= HIDDEN_TRAY_RETRIES {
                        HIDDEN_TRAY_RETRY_INTERVAL
                    } else {
                        TRAY_RECOVERY_INTERVAL
                    });
                    while let Ok(Action::Sync(status)) = rx.try_recv() {
                        tray.status = status;
                    }
                }
            }
        };
        if should_show_main_window(hidden, state.tray_ready.load(Ordering::Acquire)) && hidden {
            show_window(&app);
        }
        for action in rx {
            let result = match action {
                Action::Sync(status) => {
                    if status != tray.status {
                        tray.status = status;
                        if handle.update(move |t| t.status = status).is_none() {
                            state.tray_ready.store(false, Ordering::Release);
                            report_error(&app, "托盘连接中断，请重新启动控制中心".into());
                            break;
                        }
                    }
                    continue;
                }
                Action::Lost => {
                    show_window(&app);
                    continue;
                }
                Action::Show => {
                    show_window(&app);
                    continue;
                }
                Action::Mode(mode) => state.send(IpcCommand::SetMode { mode }),
                Action::Fan(enabled) => state.send(IpcCommand::SetFanBoost { enabled }),
                Action::Quit => {
                    app.exit(0);
                    break;
                }
                Action::Restore => {
                    request_daemon_shutdown_and_exit(app.clone(), state.clone());
                    continue;
                }
            };
            if let Err(e) = result {
                report_error(&app, e);
            }
        }
    });
}

fn update_status(status: &mut Status, event: &IpcEvent) {
    match event {
        IpcEvent::FullStatus {
            mode, fan_boost, ..
        } => {
            *status = Status {
                online: true,
                mode: (0..=3).contains(mode).then_some(*mode),
                fan: *fan_boost,
            };
        }
        IpcEvent::ModeChanged {
            success: true,
            mode,
            fan_boost,
            ..
        } => {
            status.mode = Some(*mode);
            status.fan = fan_boost.unwrap_or(false);
        }
        IpcEvent::FanBoostChanged {
            success: true,
            enabled,
            ..
        } => status.fan = *enabled,
        _ => {}
    }
}

fn ipc_loop(app: tauri::AppHandle, state: AppIpcState, actions: mpsc::Sender<Action>) {
    while !state.frontend_ready.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(50));
    }
    loop {
        if let Ok(stream) = UnixStream::connect(IPC_SOCKET_PATH) {
            if let Err(e) = handle_connection(&app, &state, &actions, stream) {
                crate::log_debug!("守护连接已断开：{e}");
            }
            state.sender.lock().unwrap().take();
            state.shutdown_result(Err("守护连接中断，无法确认硬件已还原".into()));
            let _ = actions.send(Action::Sync(Status::default()));
            let _ = app.emit("connection-status", false);
        }
        thread::sleep(Duration::from_secs(1));
    }
}

fn handle_connection(
    app: &tauri::AppHandle,
    state: &AppIpcState,
    actions: &mpsc::Sender<Action>,
    stream: UnixStream,
) -> std::io::Result<()> {
    let mut writer = stream.try_clone()?;
    writer.set_write_timeout(Some(Duration::from_secs(3)))?;
    let (tx, rx) = sync_channel::<Request>(64);
    let mut status = Status::default();
    let mut announced = false;
    let mut reader = BufReader::new(stream);
    let thread = thread::spawn(move || {
        for request in rx {
            let Ok(mut msg) = serde_json::to_vec(&request) else {
                break;
            };
            msg.push(b'\n');
            if writer.write_all(&msg).is_err() {
                break;
            }
        }
        let _ = writer.shutdown(Shutdown::Both);
    });
    let mut buf = String::new();
    loop {
        buf.clear();
        if !matches!(reader.read_line(&mut buf),Ok(n) if n>0) {
            break;
        }
        let Ok(message) = serde_json::from_str::<Response>(&buf) else {
            continue;
        };
        if let IpcEvent::FullStatus {
            protocol_version, ..
        } = &message.event
        {
            if *protocol_version < PROTOCOL_VERSION {
                let _ = app.emit(
                    "ipc-event",
                    Response::error(
                        None,
                        "Version",
                        "守护服务版本过旧，请升级并重启守护服务".into(),
                    ),
                );
                continue;
            }
            if !announced {
                *state.sender.lock().unwrap() = Some(tx.clone());
                announced = true;
                let _ = app.emit("connection-status", true);
            }
        }
        let prev = status;
        update_status(&mut status, &message.event);
        if status != prev {
            let _ = actions.send(Action::Sync(status));
        }
        match &message.event {
            IpcEvent::WakeupRequested => show_window(app),
            IpcEvent::ShutdownAck { success, message } => state.shutdown_result(if *success {
                Ok(())
            } else {
                Err(message.clone())
            }),
            IpcEvent::Error { action, message } if action == "ExitAndRestoreHardware" => {
                state.shutdown_result(Err(message.clone()))
            }
            IpcEvent::FanSpeeds { cpu, gpu } => {
                let _ = app.emit("ec-fans", (*cpu, *gpu));
            }
            _ => {
                let _ = app.emit("ipc-event", message);
            }
        }
    }
    state.sender.lock().unwrap().take();
    drop(tx);
    let _ = reader.get_ref().shutdown(Shutdown::Both);
    let _ = thread.join();
    Ok(())
}

fn start_telemetry(app: tauri::AppHandle, state: AppIpcState) {
    let ac_app = app.clone();
    thread::spawn(move || {
        loop {
            let battery = BatteryManager::read_sysfs_snapshot();
            let _ = ac_app.emit("power-sample", battery);
            thread::sleep(Duration::from_secs(1));
        }
    });
    thread::spawn(move || {
        loop {
            let readings = HardwareSensors::read_all();
            let fallback = readings.fan_cpu_rpm.is_none() || readings.fan_gpu_rpm.is_none();
            let payload = TelemetryPayload {
                cpu_temp: readings.cpu_temp,
                gpu_temp: readings.gpu_temp,
                fan_cpu_rpm: readings.fan_cpu_rpm,
                fan_gpu_rpm: readings.fan_gpu_rpm,
            };
            let _ = app.emit("telemetry", payload);
            if fallback && state.connected() {
                let _ = state.send(IpcCommand::GetFanSpeeds);
            }
            thread::sleep(Duration::from_secs(1));
        }
    });
}
