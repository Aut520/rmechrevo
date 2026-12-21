// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

use crate::battery::{BatteryInfo, BatteryManager};
use crate::ipc::{IpcCommand, IpcEvent, IPC_SOCKET_PATH};
use crate::sensors::HardwareSensors;
use crate::tuning::CustomTuningConfig;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, State};

const HIDDEN_TRAY_RETRIES: usize = 10;
const HIDDEN_TRAY_RETRY_INTERVAL: Duration = Duration::from_millis(500);
const TRAY_RECOVERY_INTERVAL: Duration = Duration::from_secs(2);

fn send_ipc_command(sender: &SyncSender<IpcCommand>, cmd: IpcCommand, source: &str) {
    if let Err(e) = sender.try_send(cmd) {
        crate::log_error!("[IPC 发送失败] 来源={}: {}", source, e);
    }
}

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
    pub battery: Option<BatteryInfo>,
}

struct AppIpcState {
    cmd_sender: SyncSender<IpcCommand>,
    is_connected: Arc<AtomicBool>,
    shutdown_ack: Arc<(Mutex<Option<bool>>, Condvar)>,
}

#[derive(Clone)]
struct TrayMenuHandles {
    mode_submenu: Submenu<tauri::Wry>,
    rage_i: CheckMenuItem<tauri::Wry>,
    bal_i: CheckMenuItem<tauri::Wry>,
    off_i: CheckMenuItem<tauri::Wry>,
    custom_i: CheckMenuItem<tauri::Wry>,
    fan_i: MenuItem<tauri::Wry>,
}

fn mode_label(mode: i32) -> &'static str {
    match mode {
        0 => "狂暴模式",
        1 => "均衡模式",
        2 => "办公模式",
        3 => "自定义模式",
        _ => "未知模式",
    }
}

impl TrayMenuHandles {
    fn sync_mode(&self, app: &tauri::AppHandle, mode: Option<i32>) {
        let handles = self.clone();
        let _ = app.run_on_main_thread(move || {
            let title = match mode {
                Some(m) => format!("当前模式：{}", mode_label(m)),
                None => "当前模式：连接中".to_string(),
            };
            let _ = handles.mode_submenu.set_text(title);
            let _ = handles.mode_submenu.set_enabled(mode.is_some());
            let _ = handles.fan_i.set_enabled(mode.is_some());
            let _ = handles.rage_i.set_checked(mode == Some(0));
            let _ = handles.bal_i.set_checked(mode == Some(1));
            let _ = handles.off_i.set_checked(mode == Some(2));
            let _ = handles.custom_i.set_checked(mode == Some(3));
        });
    }

    fn sync_fan_boost(&self, app: &tauri::AppHandle, enabled: bool) {
        let handles = self.clone();
        let _ = app.run_on_main_thread(move || {
            let label = if enabled {
                "暴风强冷：已开启"
            } else {
                "暴风强冷：已关闭"
            };
            let _ = handles.fan_i.set_text(label);
        });
    }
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
        return Err(format!("参数 {} 超出有效范围 ({}..={}): {}", key, min, max, val));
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
        return Err(format!("参数 {} 超出有效范围 ({}..={}): {}", key, min, max, val));
    }
    Ok(val)
}

fn request_daemon_shutdown_and_exit(
    cmd_sender: &SyncSender<IpcCommand>,
    is_connected: &AtomicBool,
    shutdown_ack: &(Mutex<Option<bool>>, Condvar),
) {
    if is_connected.load(Ordering::SeqCst) {
        let (lock, cvar) = shutdown_ack;
        if let Ok(mut guard) = lock.lock() {
            *guard = None;
            if cmd_sender.try_send(IpcCommand::ExitAndRestoreHardware).is_ok() {
                let _ = cvar.wait_timeout_while(guard, Duration::from_millis(2500), |ack| {
                    ack.is_none()
                });
            }
        }
    }
    std::process::exit(0);
}

#[tauri::command]
fn send_command(
    action: String,
    payload: serde_json::Value,
    state: State<'_, AppIpcState>,
) -> Result<(), String> {
    if !state.is_connected.load(Ordering::SeqCst) {
        return Err("守护服务未连接，已拒绝发送指令".into());
    }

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
                let idx = usize::try_from(raw_idx)
                    .map_err(|_| "RGB 预设索引无效".to_string())?;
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
        "InstallAcpiPatches" => IpcCommand::InstallAcpiPatches,
        "RollbackAcpiPatches" => IpcCommand::RollbackAcpiPatches,
        "InstallHibernateFix" => IpcCommand::InstallHibernateFix,
        "RollbackHibernateFix" => IpcCommand::RollbackHibernateFix,
        "ExitAndRestoreHardware" => IpcCommand::ExitAndRestoreHardware,
        "GetStatus" => IpcCommand::GetStatus,
        "WakeupGui" => IpcCommand::WakeupGui,
        other => return Err(format!("未知操作指令: {}", other)),
    };

    state
        .cmd_sender
        .try_send(cmd)
        .map_err(|e| format!("发送指令失败: {}", e))
}

#[tauri::command]
fn hide_window(app_handle: tauri::AppHandle) -> Result<(), String> {
    if let Some(window) = app_handle.get_webview_window("main") {
        match close_disposition(app_handle.tray_by_id("RMechrevo").is_some()) {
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
fn quit_app(state: State<'_, AppIpcState>) -> Result<(), String> {
    crate::log_debug!("[Tauri 客户端] 收到退出请求，通知守护服务脱机恢复出厂自主模式...");
    request_daemon_shutdown_and_exit(&state.cmd_sender, &state.is_connected, &state.shutdown_ack);
    Ok(())
}

#[tauri::command]
fn get_initial_status() -> crate::config::AppConfig {
    crate::config::AppConfig::load_readonly().unwrap_or_default()
}

#[tauri::command]
fn get_system_info() -> crate::sensors::SystemDriverStatus {
    HardwareSensors::get_system_status()
}

#[tauri::command]
fn get_hibernate_status() -> crate::hibernate::HibernateStatus {
    crate::hibernate::HibernateManager::check_status()
}

#[tauri::command]
fn get_acpi_patch_status() -> crate::acpi_patches::AcpiPatchStatus {
    crate::acpi_patches::AcpiPatchManager::check_status()
}

#[tauri::command]
fn check_ipc_connected(state: State<'_, AppIpcState>) -> bool {
    state.is_connected.load(Ordering::SeqCst)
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

    let (cmd_tx, cmd_rx): (SyncSender<IpcCommand>, Receiver<IpcCommand>) = sync_channel(64);
    let cmd_rx = Arc::new(Mutex::new(cmd_rx));
    let is_connected = Arc::new(AtomicBool::new(false));
    let fan_boost = Arc::new(AtomicBool::new(false));
    let shutdown_ack = Arc::new((Mutex::new(None), Condvar::new()));

    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .manage(AppIpcState {
            cmd_sender: cmd_tx.clone(),
            is_connected: Arc::clone(&is_connected),
            shutdown_ack: Arc::clone(&shutdown_ack),
        })
        .invoke_handler(tauri::generate_handler![
            send_command,
            hide_window,
            minimize_window,
            toggle_maximize,
            quit_app,
            get_initial_status,
            get_system_info,
            get_hibernate_status,
            get_acpi_patch_status,
            check_ipc_connected,
            crate::desktop::startup_state,
            crate::desktop::configure_startup,
            crate::desktop::matching_program
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if close_disposition(window.app_handle().tray_by_id("RMechrevo").is_some())
                    == CloseDisposition::HideToTray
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

                    let w = target_w.clamp(1160, 1440)
                        .min(logical_width.saturating_sub(32).max(960));
                    let h = target_h.clamp(740, 960)
                        .min(logical_height.saturating_sub(56).max(620));

                    let _ = window.set_size(tauri::LogicalSize::new(w, h));
                    let _ = window.center();
                }
            }

            let show_i = MenuItem::with_id(app, "show", "显示控制中心", true, None::<&str>)?;
            let sep_top = PredefinedMenuItem::separator(app)?;
            let rage_i = CheckMenuItem::with_id(app, "rage", "狂暴模式", true, false, None::<&str>)?;
            let bal_i = CheckMenuItem::with_id(app, "bal", "均衡模式", true, false, None::<&str>)?;
            let off_i = CheckMenuItem::with_id(app, "off", "办公模式", true, false, None::<&str>)?;
            let custom_i = CheckMenuItem::with_id(app, "custom", "自定义模式", true, false, None::<&str>)?;
            let mode_submenu = Submenu::with_id_and_items(
                app,
                "mode_menu",
                "当前模式：连接中",
                true,
                &[&rage_i, &bal_i, &off_i, &custom_i],
            )?;
            let fan_i = MenuItem::with_id(app, "fan", "暴风强冷：已关闭", true, None::<&str>)?;
            let sep_bottom = PredefinedMenuItem::separator(app)?;
            let quit_ui_i = MenuItem::with_id(app, "quit_ui", "关闭界面（保持后台守护）", true, None::<&str>)?;
            let quit_restore_i = MenuItem::with_id(app, "quit_restore", "还原硬件并停止服务", true, None::<&str>)?;
            let menu = Menu::with_items(
                app,
                &[
                    &show_i,
                    &sep_top,
                    &mode_submenu,
                    &fan_i,
                    &sep_bottom,
                    &quit_ui_i,
                    &quit_restore_i,
                ],
            )?;

            let tray_handles = TrayMenuHandles {
                mode_submenu,
                rage_i,
                bal_i,
                off_i,
                custom_i,
                fan_i,
            };
            let tray_handles_for_ipc = tray_handles.clone();

            tray_handles.sync_mode(&app_handle, None);
            let hidden_start = std::env::args().any(|arg| arg == "--hidden");
            let build_tray = {
                let app_handle = app_handle.clone();
                let cmd_tx = cmd_tx.clone();
                let fan_boost = Arc::clone(&fan_boost);
                let is_connected = Arc::clone(&is_connected);
                let shutdown_ack = Arc::clone(&shutdown_ack);
                move || {
                let tx_tray = cmd_tx.clone();
                let tx_tray_click = cmd_tx.clone();
                let fan_boost_tray = Arc::clone(&fan_boost);
                let is_connected_tray = Arc::clone(&is_connected);
                let shutdown_ack_tray = Arc::clone(&shutdown_ack);
                let tray_icon = tauri::image::Image::from_bytes(include_bytes!("../icons/32x32.png"))
                    .ok()
                    .or_else(|| app_handle.default_window_icon().cloned());
                let mut tray_builder = TrayIconBuilder::with_id("RMechrevo")
                    .menu(&menu)
                    .title("RMechrevo")
                    .show_menu_on_left_click(false);
                if let Some(icon) = tray_icon {
                    tray_builder = tray_builder.icon(icon);
                }
                tray_builder
                    .on_menu_event(move |app, event| {
                        let id = event.id.as_ref();
                        if matches!(id, "rage" | "bal" | "off" | "custom" | "fan")
                            && !is_connected_tray.load(Ordering::SeqCst)
                        {
                            return;
                        }
                        match id {
                            "show" => {
                                if let Some(window) = app.get_webview_window("main") {
                                    let _ = window.show();
                                    let _ = window.set_focus();
                                    send_ipc_command(&tx_tray, IpcCommand::GetStatus, "tray:show");
                                }
                            }
                            "rage" => {
                                send_ipc_command(&tx_tray, IpcCommand::SetMode { mode: 0 }, "tray:rage");
                            }
                            "bal" => {
                                send_ipc_command(&tx_tray, IpcCommand::SetMode { mode: 1 }, "tray:bal");
                            }
                            "off" => {
                                send_ipc_command(&tx_tray, IpcCommand::SetMode { mode: 2 }, "tray:off");
                            }
                            "custom" => {
                                send_ipc_command(&tx_tray, IpcCommand::SetMode { mode: 3 }, "tray:custom");
                            }
                            "fan" => {
                                let cur = fan_boost_tray.load(Ordering::SeqCst);
                                send_ipc_command(&tx_tray, IpcCommand::SetFanBoost { enabled: !cur }, "tray:fan");
                            }
                            "quit_ui" => {
                                app.exit(0);
                            }
                            "quit_restore" => {
                                crate::log_debug!("[托盘] 用户点击还原硬件并停止服务...");
                                let tx = tx_tray.clone();
                                let conn = Arc::clone(&is_connected_tray);
                                let ack = Arc::clone(&shutdown_ack_tray);
                                thread::spawn(move || {
                                    request_daemon_shutdown_and_exit(&tx, &conn, &ack);
                                });
                            }
                            _ => {}
                        }
                    })
                    .on_tray_icon_event(move |tray, event| {
                        if let TrayIconEvent::Click { .. } = event {
                            let app = tray.app_handle();
                            if let Some(window) = app.get_webview_window("main") {
                                let _ = window.show();
                                let _ = window.set_focus();
                                send_ipc_command(&tx_tray_click, IpcCommand::GetStatus, "tray:click");
                            }
                        }
                    })
                    .build(&app_handle)
                }
            };
            let tray = build_tray();
            if !hidden_start {
                if let Some(window) = app.get_webview_window("main") {
                    window.show()?;
                }
            }
            if let Err(error) = tray {
                crate::log_info!("[GUI] 等待桌面托盘服务，将在后台重试: {}", error);
                let app_retry = app_handle.clone();
                thread::spawn(move || {
                    for attempt in 1usize.. {
                        thread::sleep(if attempt <= HIDDEN_TRAY_RETRIES {
                            HIDDEN_TRAY_RETRY_INTERVAL
                        } else {
                            TRAY_RECOVERY_INTERVAL
                        });
                        let (tx, rx) = sync_channel(1);
                        let build = build_tray.clone();
                        let handle = app_retry.clone();
                        if app_retry.run_on_main_thread(move || {
                            let result = build();
                            if result.is_ok() {
                                crate::log_info!("[GUI] 托盘在第 {} 次重试后就绪", attempt);
                            } else if attempt == HIDDEN_TRAY_RETRIES
                                && should_show_main_window(hidden_start, false)
                            {
                                if hidden_start {
                                    if let Some(window) = handle.get_webview_window("main") {
                                        if let Err(error) = window.show() {
                                            crate::log_error!("[GUI] 显示托盘故障窗口失败: {}", error);
                                        }
                                    }
                                }
                                crate::log_error!("[GUI] 托盘仍不可用，保留窗口入口并继续后台重试: {:?}", result.err());
                                let _ = tx.send(false);
                                return;
                            }
                            let _ = tx.send(result.is_ok());
                        }).is_err() || rx.recv().unwrap_or(true) {
                            break;
                        }
                    }
                });
            }

            let cmd_rx_clone = Arc::clone(&cmd_rx);
            let cmd_tx_for_reconnect = cmd_tx.clone();
            let app_handle_for_ipc = app_handle.clone();
            let is_connected_for_thread = Arc::clone(&is_connected);
            let fan_boost_for_ipc = Arc::clone(&fan_boost);
            let shutdown_ack_for_ipc = Arc::clone(&shutdown_ack);

            thread::spawn(move || {
                loop {
                    match UnixStream::connect(IPC_SOCKET_PATH) {
                        Ok(stream) => {
                            crate::log_debug!("[Tauri IPC] 成功建立与硬件守护服务的长连接: {}", IPC_SOCKET_PATH);
                            is_connected_for_thread.store(true, Ordering::SeqCst);
                            send_ipc_command(&cmd_tx_for_reconnect, IpcCommand::GetStatus, "ipc:reconnect");
                            let _ = app_handle_for_ipc.emit("connection-status", serde_json::json!({
                                "connected": true,
                                "message": "硬件守护直通服务已连接"
                            }));

                            let stream_write = match stream.try_clone() {
                                Ok(s) => s,
                                Err(_) => {
                                    thread::sleep(Duration::from_secs(1));
                                    continue;
                                }
                            };

                            let conn_alive = Arc::new(AtomicBool::new(true));
                            let conn_alive_write = Arc::clone(&conn_alive);
                            let rx_clone = Arc::clone(&cmd_rx_clone);
                            let mut write_stream = stream_write;

                            let _write_handle = thread::spawn(move || {
                                while conn_alive_write.load(Ordering::SeqCst) {
                                    let cmd_opt = {
                                        let rx = rx_clone.lock().unwrap();
                                        rx.recv_timeout(Duration::from_millis(100)).ok()
                                    };
                                    if let Some(cmd) = cmd_opt {
                                        if let Ok(json) = serde_json::to_string(&cmd) {
                                            if write_stream.write_all(format!("{}\n", json).as_bytes()).is_err() {
                                                break;
                                            }
                                            let _ = write_stream.flush();
                                        }
                                    }
                                }
                            });

                            let reader = BufReader::new(stream);
                            let app_h = app_handle_for_ipc.clone();
                            for line in reader.lines() {
                                match line {
                                    Ok(text) => {
                                        if let Ok(event) = serde_json::from_str::<IpcEvent>(&text) {
                                            match &event {
                                                IpcEvent::WakeupRequested => {
                                                    if let Some(window) = app_h.get_webview_window("main") {
                                                        let _ = window.show();
                                                        let _ = window.set_focus();
                                                    }
                                                }
                                                IpcEvent::FullStatus {
                                                    mode,
                                                    custom_mode_enabled,
                                                    fan_boost: fb,
                                                    ..
                                                } => {
                                                    fan_boost_for_ipc.store(*fb, Ordering::SeqCst);
                                                    let active_mode = if *custom_mode_enabled { 3 } else { *mode };
                                                    tray_handles_for_ipc.sync_mode(&app_h, Some(active_mode));
                                                    tray_handles_for_ipc.sync_fan_boost(&app_h, *fb);
                                                }
                                                IpcEvent::ModeChanged {
                                                    success: true,
                                                    mode,
                                                    ..
                                                } => {
                                                    tray_handles_for_ipc.sync_mode(&app_h, Some(*mode));
                                                }
                                                IpcEvent::CustomModeChanged {
                                                    success: true,
                                                    enabled,
                                                    ..
                                                } => {
                                                    if *enabled {
                                                        tray_handles_for_ipc.sync_mode(&app_h, Some(3));
                                                    } else {
                                                        send_ipc_command(&cmd_tx_for_reconnect, IpcCommand::GetStatus, "ipc:custom_exit");
                                                    }
                                                }
                                                IpcEvent::FanBoostChanged {
                                                    success: true,
                                                    enabled,
                                                    ..
                                                } => {
                                                    fan_boost_for_ipc.store(*enabled, Ordering::SeqCst);
                                                    tray_handles_for_ipc.sync_fan_boost(&app_h, *enabled);
                                                }
                                                IpcEvent::ShutdownAck { success, .. } => {
                                                    let (lock, cvar) = &*shutdown_ack_for_ipc;
                                                    if let Ok(mut guard) = lock.lock() {
                                                        *guard = Some(*success);
                                                        cvar.notify_all();
                                                    }
                                                }
                                                _ => {}
                                            }
                                            let _ = app_h.emit("ipc-event", event);
                                        }
                                    }
                                    Err(_) => break,
                                }
                            }

                            conn_alive.store(false, Ordering::SeqCst);
                            is_connected_for_thread.store(false, Ordering::SeqCst);
                            tray_handles_for_ipc.sync_mode(&app_handle_for_ipc, None);
                            crate::log_debug!("[Tauri IPC] 守护连接中断，准备进入自动重连循环...");
                            let _ = app_handle_for_ipc.emit("connection-status", serde_json::json!({
                                "connected": false,
                                "message": "硬件守护服务连接中断 (正在自动重连...)"
                            }));
                        }
                        Err(_) => {
                            is_connected_for_thread.store(false, Ordering::SeqCst);
                            let _ = app_handle_for_ipc.emit("connection-status", serde_json::json!({
                                "connected": false,
                                "message": "硬件守护连接中..."
                            }));
                        }
                    }
                    thread::sleep(Duration::from_secs(1));
                }
            });

            let app_handle_for_sensors = app_handle.clone();
            thread::spawn(move || {
                loop {
                    thread::sleep(Duration::from_secs(1));
                    let readings = HardwareSensors::read_all();
                    let bat_info = BatteryManager::read_sysfs_snapshot();
                    let payload = TelemetryPayload {
                        cpu_temp: readings.cpu_temp,
                        gpu_temp: readings.gpu_temp,
                        fan_cpu_rpm: readings.fan_cpu_rpm,
                        fan_gpu_rpm: readings.fan_gpu_rpm,
                        battery: bat_info,
                    };
                    let _ = app_handle_for_sensors.emit("telemetry", payload);
                }
            });

            Ok(())
        })
        .run(tauri::generate_context!())?;

    Ok(())
}

#[cfg(test)]
mod startup_tray_tests {
    use super::{close_disposition, should_show_main_window, CloseDisposition};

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
