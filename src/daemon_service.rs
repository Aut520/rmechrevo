// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

use crate::acpi_patches::AcpiPatchManager;
use crate::battery::{BatteryLimitMode, BatteryManager};
use crate::drivers::{DriverManager, DriverStatus};
use crate::gpu_mode::{GpuModeManager, GpuOutputMode};
use crate::hibernate::HibernateManager;
use crate::hotkeys::{HotkeyListener, HotkeyStatus};
use crate::ipc::{IpcCommand, IpcEvent, IPC_MAX_LINE_BYTES, IPC_SOCKET_DIR, IPC_SOCKET_PATH};
use crate::profile::{PerformanceMode, ProfileManager};
use crate::rgb::{RgbEffectMode, RgbKeyboard};
use crate::switches::LaptopSwitches;
use crate::tuning::{CustomTuningConfig, TuningManager};
use std::ffi::{CStr, CString};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

static ACTIVE_CONFIG: OnceLock<Arc<Mutex<crate::config::AppConfig>>> = OnceLock::new();
static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);

pub fn request_shutdown() {
    SHUTDOWN_REQUESTED.store(true, Ordering::SeqCst);
}

extern "C" fn handle_exit_signal(_sig: libc::c_int) {
    request_shutdown();
}

pub fn run_daemon_entrypoint() -> Result<(), Box<dyn std::error::Error>> {
    crate::logger::init_log_level();
    let is_root = unsafe { libc::geteuid() == 0 };
    if !is_root {
        eprintln!("错误：rmechrevo-daemon 需要 root 权限运行 (sudo systemctl start rmechrevo-daemon)");
        std::process::exit(1);
    }

    SHUTDOWN_REQUESTED.store(false, Ordering::SeqCst);
    unsafe {
        libc::signal(libc::SIGINT, handle_exit_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGTERM, handle_exit_signal as *const () as libc::sighandler_t);
    }

    run_daemon_server()
}

pub fn flush_pending_config() {
    if let Some(cfg_arc) = ACTIVE_CONFIG.get() {
        if let Ok(cfg) = cfg_arc.lock() {
            let _ = cfg.save_if_dirty();
        }
    }
}

#[derive(Clone, Copy)]
struct PeerCred {
    pid: libc::pid_t,
    uid: libc::uid_t,
    gid: libc::gid_t,
}

fn get_peer_cred(stream: &UnixStream) -> Option<PeerCred> {
    let mut ucred = libc::ucred {
        pid: 0,
        uid: u32::MAX,
        gid: u32::MAX,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let ret = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut ucred as *mut libc::ucred as *mut libc::c_void,
            &mut len,
        )
    };
    if ret == 0 && len as usize == std::mem::size_of::<libc::ucred>() {
        Some(PeerCred {
            pid: ucred.pid,
            uid: ucred.uid,
            gid: ucred.gid,
        })
    } else {
        None
    }
}

fn lookup_group_gid(name: &str) -> Option<libc::gid_t> {
    let c_name = CString::new(name).ok()?;
    unsafe {
        let grp = libc::getgrnam(c_name.as_ptr());
        if grp.is_null() {
            None
        } else {
            Some((*grp).gr_gid)
        }
    }
}

fn user_in_groups(uid: libc::uid_t, primary_gid: libc::gid_t, group_names: &[&str]) -> bool {
    let target_gids: Vec<libc::gid_t> = group_names
        .iter()
        .filter_map(|name| lookup_group_gid(name))
        .collect();
    if target_gids.is_empty() {
        return false;
    }
    if target_gids.contains(&primary_gid) {
        return true;
    }

    let username = unsafe {
        let pwd = libc::getpwuid(uid);
        if pwd.is_null() || (*pwd).pw_name.is_null() {
            return false;
        }
        CStr::from_ptr((*pwd).pw_name).to_owned()
    };

    let mut ngroups: libc::c_int = 32;
    let mut groups: Vec<libc::gid_t> = vec![0; ngroups as usize];
    let ret = unsafe {
        libc::getgrouplist(
            username.as_ptr(),
            primary_gid,
            groups.as_mut_ptr(),
            &mut ngroups,
        )
    };
    if ret == -1 && ngroups > 0 {
        groups.resize(ngroups as usize, 0);
        let ret2 = unsafe {
            libc::getgrouplist(
                username.as_ptr(),
                primary_gid,
                groups.as_mut_ptr(),
                &mut ngroups,
            )
        };
        if ret2 < 0 {
            return false;
        }
    } else if ret < 0 {
        return false;
    }

    let count = (ngroups.max(0) as usize).min(groups.len());
    groups[..count].iter().any(|g| target_gids.contains(g))
}

fn is_connection_authorized(cred: PeerCred) -> bool {
    if cred.uid == 0 {
        return true;
    }
    if cred.uid < 1000 || cred.uid == 65534 {
        return false;
    }
    let runtime_dir = format!("/run/user/{}", cred.uid);
    if Path::new(&runtime_dir).exists() {
        return true;
    }
    user_in_groups(cred.uid, cred.gid, &["rmechrevo", "sudo", "wheel"])
}

fn read_proc_start_time(pid: libc::pid_t) -> Option<String> {
    let stat = fs::read_to_string(format!("/proc/{}/stat", pid)).ok()?;
    let rparen = stat.rfind(')')?;
    let after = stat.get(rparen + 1..)?;
    after.split_whitespace().nth(19).map(|s| s.to_string())
}

fn authorize_privileged(cred: PeerCred) -> Result<(), String> {
    if cred.uid == 0 {
        return Ok(());
    }
    let start_time = read_proc_start_time(cred.pid).unwrap_or_else(|| "0".to_string());
    let proc_spec = format!("{},{},{}", cred.pid, start_time, cred.uid);
    match Command::new("pkcheck")
        .args([
            "--action-id",
            "com.rmechrevo.system-admin",
            "--process",
            &proc_spec,
            "--allow-user-interaction",
        ])
        .output()
    {
        Ok(out) => {
            if out.status.success() {
                return Ok(());
            }
            let stderr = String::from_utf8_lossy(&out.stderr);
            let missing_action = stderr.contains("not registered")
                || stderr.contains("does not exist")
                || stderr.contains("No such")
                || out.status.code() == Some(127);
            if missing_action && user_in_groups(cred.uid, cred.gid, &["sudo", "wheel", "adm", "rmechrevo"]) {
                return Ok(());
            }
            Err("Polkit 权限校验未通过，已拒绝执行系统级操作".to_string())
        }
        Err(_) => {
            if user_in_groups(cred.uid, cred.gid, &["sudo", "wheel", "adm", "rmechrevo"]) {
                Ok(())
            } else {
                Err("权限不足，仅管理员组成员可执行该系统级操作".to_string())
            }
        }
    }
}

fn send_to_client(stream: &mut UnixStream, event: &IpcEvent) {
    if let Ok(json_str) = serde_json::to_string(event) {
        let _ = stream.set_write_timeout(Some(Duration::from_millis(50)));
        let _ = stream.write_all(format!("{}\n", json_str).as_bytes());
    }
}

fn validate_custom_tuning(cfg: &CustomTuningConfig) -> Result<(), String> {
    cfg.fan_tables()?;
    if !(35..=140).contains(&cfg.cpu_pl1) {
        return Err(format!("CPU PL1 超出有效范围 (35..=140): {}", cfg.cpu_pl1));
    }
    if !(35..=140).contains(&cfg.cpu_pl2) {
        return Err(format!("CPU PL2 超出有效范围 (35..=140): {}", cfg.cpu_pl2));
    }
    if !(35..=215).contains(&cfg.cpu_pl4) {
        return Err(format!("CPU PL4 超出有效范围 (35..=215): {}", cfg.cpu_pl4));
    }
    if cfg.cpu_pl1 > cfg.cpu_pl2 || cfg.cpu_pl2 > cfg.cpu_pl4 {
        return Err(format!(
            "功耗墙顺序非法: 必须满足 cpu_pl1 ({}) <= cpu_pl2 ({}) <= cpu_pl4 ({})",
            cfg.cpu_pl1, cfg.cpu_pl2, cfg.cpu_pl4
        ));
    }
    if !(-500..=500).contains(&cfg.gpu_core_offset) {
        return Err(format!("GPU 核心频率偏移超出有效范围 (-500..=500): {}", cfg.gpu_core_offset));
    }
    if !(-1000..=1500).contains(&cfg.gpu_mem_offset) {
        return Err(format!("GPU 显存频率偏移超出有效范围 (-1000..=1500): {}", cfg.gpu_mem_offset));
    }
    if !(0..=25).contains(&cfg.gpu_dynamic_boost) {
        return Err(format!("GPU 动态加速超出有效范围 (0..=25): {}", cfg.gpu_dynamic_boost));
    }
    if !(20..=100).contains(&cfg.fan_left_duty) {
        return Err(format!("左风扇转速超出有效范围 (20..=100): {}", cfg.fan_left_duty));
    }
    if !(20..=100).contains(&cfg.fan_right_duty) {
        return Err(format!("右风扇转速超出有效范围 (20..=100): {}", cfg.fan_right_duty));
    }
    Ok(())
}

struct ModeRuntimeState<'a> {
    current_mode: &'a Mutex<PerformanceMode>,
    fan_boost: &'a Mutex<bool>,
    turbo_sub_mode: &'a Mutex<i32>,
    custom_mode_enabled: &'a Mutex<bool>,
    custom_tuning: &'a Mutex<CustomTuningConfig>,
    app_config_storage: &'a Mutex<crate::config::AppConfig>,
}

fn current_gpu_display(dgpu_runtime_off: &AtomicBool) -> (GpuOutputMode, String, String) {
    let actual = GpuModeManager::detect_current_mode();
    match actual {
        GpuOutputMode::Hybrid if dgpu_runtime_off.load(Ordering::SeqCst) => (
            actual,
            "纯核显省电 (独显断电)".to_string(),
            "integrated_only".to_string(),
        ),
        GpuOutputMode::Direct => {
            dgpu_runtime_off.store(false, Ordering::SeqCst);
            (actual, actual.name().to_string(), actual.code().to_string())
        }
        _ => (actual, actual.name().to_string(), actual.code().to_string()),
    }
}

fn log_restore_step(step: &str, res: Result<(), String>) {
    if let Err(e) = res {
        crate::log_error!("[Daemon] 脱机还原步骤失败 ({}): {}", step, e);
    }
}

fn apply_mode_transition(
    state: &ModeRuntimeState<'_>,
    profile_mgr: &ProfileManager,
    tuning_mgr: &TuningManager,
    target_mode: PerformanceMode,
    new_tuning: Option<CustomTuningConfig>,
    clients: &Arc<Mutex<Vec<UnixStream>>>,
    source: &str,
) -> Result<(String, String), String> {
    let old_mode = *state.current_mode.lock().unwrap();
    let was_custom = *state.custom_mode_enabled.lock().unwrap() || old_mode == PerformanceMode::Custom;
    let was_silent_turbo = !was_custom
        && old_mode == PerformanceMode::Rage
        && *state.turbo_sub_mode.lock().unwrap() == 0;
    let old_tuning = state.custom_tuning.lock().unwrap().clone();
    let target_is_custom = target_mode == PerformanceMode::Custom;
    let active_tuning = new_tuning.clone().unwrap_or_else(|| old_tuning.clone());

    let (mode_msg, tuning_msg) = if target_is_custom {
        tuning_mgr.set_silent_turbo(false)?;
        let res = tuning_mgr
            .apply_tuning(&active_tuning)
            .and_then(|t_msg| profile_mgr.apply_mode(PerformanceMode::Custom).map(|m_msg| (m_msg, t_msg)));
        match res {
            Ok(msgs) => msgs,
            Err(e) => {
                if was_custom {
                    if new_tuning.is_some() {
                        if let Err(re) = tuning_mgr.apply_tuning(&old_tuning) {
                            crate::log_error!("[性能模式] 回滚旧自定义调优失败: {}", re);
                        }
                    }
                } else {
                    if let Err(re) = tuning_mgr.enable_custom_mode(false) {
                        crate::log_error!("[性能模式] 回滚关闭自定义模式失败: {}", re);
                    }
                    if let Err(re) = profile_mgr.apply_mode(old_mode) {
                        crate::log_error!("[性能模式] 回滚原性能模式失败: {}", re);
                    }
                    if was_silent_turbo {
                        if let Err(re) = tuning_mgr.set_silent_turbo(true) {
                            crate::log_error!("[性能模式] 回滚静音狂暴状态失败: {}", re);
                        }
                    }
                }
                return Err(e);
            }
        }
    } else {
        if was_custom {
            tuning_mgr.enable_custom_mode(false)?;
        }
        let res = if target_mode != PerformanceMode::Rage {
            tuning_mgr.set_silent_turbo(false)
        } else {
            Ok(())
        }
        .and_then(|_| profile_mgr.apply_mode(target_mode));
        match res {
            Ok(m_msg) => (m_msg, String::new()),
            Err(e) => {
                if was_custom {
                    if let Err(re) = tuning_mgr.apply_tuning(&old_tuning) {
                        crate::log_error!("[性能模式] 回滚自定义调优失败: {}", re);
                    }
                    if let Err(re) = profile_mgr.apply_mode(PerformanceMode::Custom) {
                        crate::log_error!("[性能模式] 回滚自定义模式失败: {}", re);
                    }
                }
                return Err(e);
            }
        }
    };

    if let Some(cfg_to_store) = new_tuning.as_ref() {
        *state.custom_tuning.lock().unwrap() = cfg_to_store.clone();
    }
    *state.current_mode.lock().unwrap() = target_mode;
    *state.custom_mode_enabled.lock().unwrap() = target_is_custom;
    if target_mode != PerformanceMode::Rage {
        *state.turbo_sub_mode.lock().unwrap() = 1;
    }
    let was_boost = {
        let mut fb = state.fan_boost.lock().unwrap();
        let prev = *fb;
        *fb = false;
        prev
    };
    {
        let mut cfg = state.app_config_storage.lock().unwrap();
        cfg.performance_mode = target_mode.to_i32();
        cfg.fan_boost = false;
        if target_mode != PerformanceMode::Rage {
            cfg.turbo_sub_mode = 1;
        }
        if let Some(cfg_to_store) = new_tuning {
            cfg.custom_tuning = cfg_to_store;
        }
        cfg.mark_dirty();
    }

    broadcast_event(
        clients,
        &IpcEvent::ModeChanged {
            success: true,
            mode: target_mode.to_i32(),
            mode_name: target_mode.name().to_string(),
            source: source.to_string(),
            result: if target_is_custom {
                tuning_msg.clone()
            } else {
                mode_msg.clone()
            },
        },
    );
    if was_boost {
        broadcast_event(
            clients,
            &IpcEvent::FanBoostChanged {
                success: true,
                enabled: false,
                message: "切换性能模式，暴风强冷已退出".into(),
            },
        );
    }

    Ok((mode_msg, tuning_msg))
}

fn start_hotkey_listener(
    clients: Arc<Mutex<Vec<UnixStream>>>,
    mode_op_lock: Arc<Mutex<()>>,
    current_mode: Arc<Mutex<PerformanceMode>>,
    fan_boost: Arc<Mutex<bool>>,
    turbo_sub_mode: Arc<Mutex<i32>>,
    custom_mode_enabled: Arc<Mutex<bool>>,
    custom_tuning: Arc<Mutex<CustomTuningConfig>>,
    app_config_storage: Arc<Mutex<crate::config::AppConfig>>,
    profile_mgr: Arc<ProfileManager>,
    tuning_mgr: Arc<TuningManager>,
) -> HotkeyStatus {
    let (_listener, status) = HotkeyListener::start(move || {
        let _op_guard = mode_op_lock.lock().unwrap();
        let old_mode = *current_mode.lock().unwrap();
        let cur_hw = profile_mgr.get_current_mode();
        let next_mode = cur_hw.next();

        crate::log_debug!("[物理按键] 切换模式 -> {}", next_mode.name());
        let refs = ModeRuntimeState {
            current_mode: &current_mode,
            fan_boost: &fan_boost,
            turbo_sub_mode: &turbo_sub_mode,
            custom_mode_enabled: &custom_mode_enabled,
            custom_tuning: &custom_tuning,
            app_config_storage: &app_config_storage,
        };
        if let Err(e) = apply_mode_transition(
            &refs,
            &profile_mgr,
            &tuning_mgr,
            next_mode,
            None,
            &clients,
            "机身物理按键",
        ) {
            broadcast_event(
                &clients,
                &IpcEvent::ModeChanged {
                    success: false,
                    mode: old_mode.to_i32(),
                    mode_name: old_mode.name().to_string(),
                    source: "机身物理按键".to_string(),
                    result: e,
                },
            );
        }
    });
    status
}

pub fn run_daemon_server() -> Result<(), Box<dyn std::error::Error>> {
    crate::logger::init_log_level();
    crate::log_info!("[Daemon] 启动硬件守护服务");

    let saved_cfg = crate::config::AppConfig::load();

    let profile_mgr = Arc::new(ProfileManager::new());
    let tuning_mgr = Arc::new(TuningManager::new());
    let rgb_mgr = Arc::new(RgbKeyboard::new());

    let init_mode = PerformanceMode::from_i32(saved_cfg.performance_mode);
    let current_mode = Arc::new(Mutex::new(init_mode));
    let turbo_sub_mode = Arc::new(Mutex::new(saved_cfg.turbo_sub_mode));
    let custom_mode_enabled = Arc::new(Mutex::new(init_mode == PerformanceMode::Custom));
    let rgb_power = Arc::new(Mutex::new(saved_cfg.rgb_power));
    let rgb_color = Arc::new(Mutex::new((saved_cfg.rgb_r, saved_cfg.rgb_g, saved_cfg.rgb_b)));
    let rgb_brightness = Arc::new(Mutex::new(saved_cfg.rgb_brightness));
    let rgb_effect_mode = Arc::new(Mutex::new(saved_cfg.rgb_effect_mode));
    let battery_mode = Arc::new(Mutex::new(BatteryLimitMode::from_i32(saved_cfg.battery_limit_mode)));
    let custom_tuning = Arc::new(Mutex::new(saved_cfg.custom_tuning.clone()));
    DriverManager::load_kernel_modules();
    let driver_status = Arc::new(Mutex::new(DriverManager::check_status()));
    let init_cur_gpu = GpuModeManager::detect_current_mode();
    let init_nvram_gpu = GpuModeManager::detect_nvram_mode();
    let init_pending_gpu = if init_cur_gpu != GpuOutputMode::Unknown
        && init_nvram_gpu != GpuOutputMode::Unknown
        && init_cur_gpu != init_nvram_gpu
    {
        Some(init_nvram_gpu.name().to_string())
    } else {
        None
    };
    let pending_gpu_mode: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(init_pending_gpu));
    let dgpu_runtime_off = Arc::new(AtomicBool::new(false));
    let mode_op_lock = Arc::new(Mutex::new(()));
    let app_config_storage = Arc::new(Mutex::new(saved_cfg.clone()));
    let _ = ACTIVE_CONFIG.set(Arc::clone(&app_config_storage));
    let clients: Arc<Mutex<Vec<UnixStream>>> = Arc::new(Mutex::new(Vec::new()));

    fs::create_dir_all(IPC_SOCKET_DIR)?;
    if Path::new(IPC_SOCKET_PATH).exists() {
        let _ = fs::remove_file(IPC_SOCKET_PATH);
    }

    let socket_gid = lookup_group_gid("sudo")
        .or_else(|| lookup_group_gid("wheel"))
        .or_else(|| lookup_group_gid("rmechrevo"));

    if let Some(gid) = socket_gid {
        if let Ok(c_dir) = CString::new(IPC_SOCKET_DIR) {
            unsafe {
                libc::chown(c_dir.as_ptr(), 0, gid);
            }
        }
        fs::set_permissions(IPC_SOCKET_DIR, fs::Permissions::from_mode(0o750))?;
    } else {
        fs::set_permissions(IPC_SOCKET_DIR, fs::Permissions::from_mode(0o700))?;
    }

    let listener = UnixListener::bind(IPC_SOCKET_PATH)?;
    if let Some(gid) = socket_gid {
        if let Ok(c_path) = CString::new(IPC_SOCKET_PATH) {
            unsafe {
                libc::chown(c_path.as_ptr(), 0, gid);
            }
        }
        fs::set_permissions(IPC_SOCKET_PATH, fs::Permissions::from_mode(0o660))?;
    } else {
        fs::set_permissions(IPC_SOCKET_PATH, fs::Permissions::from_mode(0o600))?;
    }
    listener.set_nonblocking(true)?;
    crate::log_info!("[Daemon] IPC 就绪: {}", IPC_SOCKET_PATH);

    let cfg_for_timer = Arc::clone(&app_config_storage);
    thread::spawn(move || {
        loop {
            if SHUTDOWN_REQUESTED.load(Ordering::Relaxed) {
                break;
            }
            thread::sleep(Duration::from_secs(5));
            if SHUTDOWN_REQUESTED.load(Ordering::Relaxed) {
                break;
            }
            if let Ok(cfg) = cfg_for_timer.lock() {
                let _ = cfg.save_if_dirty();
            }
        }
    });

    {
        let ds = driver_status.lock().unwrap();
        crate::log_debug!(
            "[驱动检测] 就绪={}, acpi_call={}, uniwill={}, 按键={}",
            ds.ready, ds.acpi_call_loaded, ds.uniwill_loaded, ds.hotkey_ready
        );
        if !ds.ready {
            crate::log_info!("[驱动检测] {}", ds.message);
        }
    }

    {
        use crate::ec::{EcInterface, registers};
        let ec = EcInterface::new();
        let _ = ec.write(registers::ADDR_AP_OEM, registers::FLAG_AP_OEM_ONLINE);
        let cur_66 = ec.read(registers::ADDR_SUPPORT_BYTE2).unwrap_or(0);
        let _ = ec.write(registers::ADDR_SUPPORT_BYTE2, cur_66 | registers::FLAG_RGB_SUPPORT);
    }

    rgb_mgr.restore_state(
        saved_cfg.rgb_power,
        saved_cfg.rgb_r,
        saved_cfg.rgb_g,
        saved_cfg.rgb_b,
        saved_cfg.rgb_brightness,
        saved_cfg.rgb_effect_mode,
    );
    if init_mode == PerformanceMode::Custom {
        let _ = tuning_mgr.set_silent_turbo(false);
        let _ = tuning_mgr.apply_tuning(&saved_cfg.custom_tuning);
        let _ = profile_mgr.apply_mode(PerformanceMode::Custom);
    } else {
        let _ = profile_mgr.apply_mode(init_mode);
        let _ = tuning_mgr.set_silent_turbo(init_mode == PerformanceMode::Rage && saved_cfg.turbo_sub_mode == 0);
    }
    let _ = LaptopSwitches::set_fn_lock(saved_cfg.fn_lock);
    let _ = LaptopSwitches::set_win_lock(saved_cfg.win_lock);
    let _ = LaptopSwitches::set_touchpad_disabled(saved_cfg.touchpad_disabled);
    let _ = BatteryManager::set_limit(BatteryLimitMode::from_i32(saved_cfg.battery_limit_mode));

    let fan_boost = Arc::new(Mutex::new(profile_mgr.get_fan_boost_status().unwrap_or(false)));

    let hotkey_status = start_hotkey_listener(
        Arc::clone(&clients),
        Arc::clone(&mode_op_lock),
        Arc::clone(&current_mode),
        Arc::clone(&fan_boost),
        Arc::clone(&turbo_sub_mode),
        Arc::clone(&custom_mode_enabled),
        Arc::clone(&custom_tuning),
        Arc::clone(&app_config_storage),
        Arc::clone(&profile_mgr),
        Arc::clone(&tuning_mgr),
    );
    let hotkey_connected = Arc::new(AtomicBool::new(matches!(hotkey_status, HotkeyStatus::Connected(_))));

    match &hotkey_status {
        HotkeyStatus::Connected(p) => crate::log_debug!("[物理按键] 已成功挂钩物理输入设备: {:?}", p),
        HotkeyStatus::PermissionDenied(p) => crate::log_error!("[物理按键] 权限不足: {:?}", p),
        HotkeyStatus::DeviceNotFound => crate::log_error!("[物理按键] 未找到 Uniwill WMI hotkeys 设备"),
    }

    crate::log_debug!("[硬件开关] uniwill sysfs 可用性: {}", LaptopSwitches::is_available());
    crate::log_debug!("[显卡模式] 当前系统输出模式: {}", GpuModeManager::detect_current_mode().name());
    crate::log_debug!("[硬件补丁] ACPI 睡眠修复状态: {}", AcpiPatchManager::check_status().message);
    crate::log_debug!("[守护进程] 等待桌面 GUI 控制台连接...\n");

    loop {
        if SHUTDOWN_REQUESTED.load(Ordering::Relaxed) {
            break;
        }
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let Some(cred) = get_peer_cred(&stream) else {
                    continue;
                };
                if !is_connection_authorized(cred) {
                    crate::log_error!("[IPC 安全] 拒绝未授权连接: uid={}, pid={}", cred.uid, cred.pid);
                    continue;
                }

                crate::log_debug!("[IPC 连接] 收到桌面 GUI 客户端接入 (uid={}, pid={})", cred.uid, cred.pid);

                let cur_mode = *current_mode.lock().unwrap();
                let is_boost = *fan_boost.lock().unwrap();
                let sub_m = *turbo_sub_mode.lock().unwrap();
                let is_rgb_on = *rgb_power.lock().unwrap();
                let (r, g, b) = *rgb_color.lock().unwrap();
                let rgb_bri = *rgb_brightness.lock().unwrap();
                let rgb_eff = *rgb_effect_mode.lock().unwrap();
                let bat_m = *battery_mode.lock().unwrap();
                let tuning_val = custom_tuning.lock().unwrap().clone();
                let ds_val = driver_status.lock().unwrap().clone();
                let is_custom_on = *custom_mode_enabled.lock().unwrap();
                let (_, cur_gpu_name, cur_gpu_code) = current_gpu_display(&dgpu_runtime_off);
                let pending_gpu = pending_gpu_mode.lock().unwrap().clone();

                let initial_status = IpcEvent::FullStatus {
                    mode: cur_mode.to_i32(),
                    turbo_sub_mode: sub_m,
                    custom_mode_enabled: is_custom_on,
                    fan_boost: is_boost,
                    fn_lock: LaptopSwitches::get_fn_lock(),
                    win_lock: LaptopSwitches::get_win_lock(),
                    touchpad_disabled: LaptopSwitches::get_touchpad_disabled(),
                    rgb_power: is_rgb_on,
                    rgb_r: r,
                    rgb_g: g,
                    rgb_b: b,
                    rgb_brightness: rgb_bri,
                    rgb_effect_mode: rgb_eff,
                    battery_limit_mode: bat_m.to_i32(),
                    battery_info: BatteryManager::get_battery_info(bat_m),
                    tuning: tuning_val,
                    gpu_mode: cur_gpu_name,
                    gpu_mode_code: cur_gpu_code,
                    pending_gpu_mode: pending_gpu,
                    driver_status: ds_val,
                    acpi_patch_status: AcpiPatchManager::check_status(),
                    hibernate_status: HibernateManager::check_status(),
                };
                send_to_client(&mut stream, &initial_status);

                let mut client_list = clients.lock().unwrap();
                let stream_clone = match stream.try_clone() {
                    Ok(s) => s,
                    Err(_) => continue,
                };
                client_list.push(stream_clone);
                drop(client_list);

                let clients_for_worker = Arc::clone(&clients);
                let mode_op_worker = Arc::clone(&mode_op_lock);
                let mode_for_worker = Arc::clone(&current_mode);
                let fan_for_worker = Arc::clone(&fan_boost);
                let turbo_sub_worker = Arc::clone(&turbo_sub_mode);
                let custom_mode_worker = Arc::clone(&custom_mode_enabled);
                let rgb_p_worker = Arc::clone(&rgb_power);
                let rgb_c_worker = Arc::clone(&rgb_color);
                let rgb_b_worker = Arc::clone(&rgb_brightness);
                let rgb_e_worker = Arc::clone(&rgb_effect_mode);
                let bat_m_worker = Arc::clone(&battery_mode);
                let tuning_for_worker = Arc::clone(&custom_tuning);
                let ds_for_worker = Arc::clone(&driver_status);
                let pending_gpu_worker = Arc::clone(&pending_gpu_mode);
                let dgpu_off_worker = Arc::clone(&dgpu_runtime_off);
                let hotkey_conn_worker = Arc::clone(&hotkey_connected);
                let cfg_for_worker = Arc::clone(&app_config_storage);
                let profile_mgr_worker = Arc::clone(&profile_mgr);
                let tuning_mgr_worker = Arc::clone(&tuning_mgr);
                let rgb_mgr_worker = Arc::clone(&rgb_mgr);

                thread::spawn(move || {
                    handle_client(
                        stream,
                        cred,
                        clients_for_worker,
                        mode_op_worker,
                        mode_for_worker,
                        fan_for_worker,
                        turbo_sub_worker,
                        custom_mode_worker,
                        rgb_p_worker,
                        rgb_c_worker,
                        rgb_b_worker,
                        rgb_e_worker,
                        bat_m_worker,
                        tuning_for_worker,
                        ds_for_worker,
                        pending_gpu_worker,
                        dgpu_off_worker,
                        hotkey_conn_worker,
                        cfg_for_worker,
                        profile_mgr_worker,
                        tuning_mgr_worker,
                        rgb_mgr_worker,
                    );
                });
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(50));
            }
            Err(e) => {
                crate::log_error!("[IPC 错误] 接收客户端连接失败: {}", e);
                thread::sleep(Duration::from_millis(50));
            }
        }
    }

    flush_pending_config();
    restore_hardware_independent_mode();
    let _ = fs::remove_file(IPC_SOCKET_PATH);
    crate::log_info!("[Daemon] 硬件脱机还原完毕，守护服务退出");
    Ok(())
}

fn handle_client(
    stream: UnixStream,
    cred: PeerCred,
    clients: Arc<Mutex<Vec<UnixStream>>>,
    mode_op_lock: Arc<Mutex<()>>,
    current_mode: Arc<Mutex<PerformanceMode>>,
    fan_boost: Arc<Mutex<bool>>,
    turbo_sub_mode: Arc<Mutex<i32>>,
    custom_mode_enabled: Arc<Mutex<bool>>,
    rgb_power: Arc<Mutex<bool>>,
    rgb_color: Arc<Mutex<(u8, u8, u8)>>,
    rgb_brightness: Arc<Mutex<u8>>,
    rgb_effect_mode: Arc<Mutex<i32>>,
    battery_mode: Arc<Mutex<BatteryLimitMode>>,
    custom_tuning: Arc<Mutex<CustomTuningConfig>>,
    driver_status: Arc<Mutex<DriverStatus>>,
    pending_gpu_mode: Arc<Mutex<Option<String>>>,
    dgpu_runtime_off: Arc<AtomicBool>,
    hotkey_connected: Arc<AtomicBool>,
    app_config_storage: Arc<Mutex<crate::config::AppConfig>>,
    profile_mgr: Arc<ProfileManager>,
    tuning_mgr: Arc<TuningManager>,
    rgb_mgr: Arc<RgbKeyboard>,
) {
    let mut reply_stream = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let mut reader = BufReader::new(stream);
    let mut line = String::new();

    loop {
        line.clear();
        let bytes_read = match (&mut reader).take(IPC_MAX_LINE_BYTES as u64).read_line(&mut line) {
            Ok(n) => n,
            Err(_) => break,
        };
        if bytes_read == 0 {
            break;
        }
        if bytes_read >= IPC_MAX_LINE_BYTES && !line.ends_with('\n') {
            let mut discard = String::new();
            let _ = reader.read_line(&mut discard);
            send_to_client(
                &mut reply_stream,
                &IpcEvent::Error {
                    action: "IPC".to_string(),
                    message: format!("单行指令超过最大长度限制 ({} 字节)", IPC_MAX_LINE_BYTES),
                },
            );
            continue;
        }

        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let cmd = match serde_json::from_str::<IpcCommand>(trimmed) {
            Ok(c) => c,
            Err(e) => {
                send_to_client(
                    &mut reply_stream,
                    &IpcEvent::Error {
                        action: "IPC".to_string(),
                        message: format!("指令格式错误: {}", e),
                    },
                );
                continue;
            }
        };

        match cmd {
            IpcCommand::SetMode { mode } => {
                let Some(new_mode) = PerformanceMode::try_from_i32(mode) else {
                    send_to_client(
                        &mut reply_stream,
                        &IpcEvent::Error {
                            action: "SetMode".to_string(),
                            message: format!("无效的性能模式: {}", mode),
                        },
                    );
                    continue;
                };

                let _op_guard = mode_op_lock.lock().unwrap();
                let old_mode = *current_mode.lock().unwrap();
                crate::log_debug!("[面板指令] 切换性能模式 -> {}", new_mode.name());
                let refs = ModeRuntimeState {
                    current_mode: &current_mode,
                    fan_boost: &fan_boost,
                    turbo_sub_mode: &turbo_sub_mode,
                    custom_mode_enabled: &custom_mode_enabled,
                    custom_tuning: &custom_tuning,
                    app_config_storage: &app_config_storage,
                };
                if let Err(e) = apply_mode_transition(
                    &refs,
                    &profile_mgr,
                    &tuning_mgr,
                    new_mode,
                    None,
                    &clients,
                    "桌面控制台面板",
                ) {
                    broadcast_event(
                        &clients,
                        &IpcEvent::ModeChanged {
                            success: false,
                            mode: old_mode.to_i32(),
                            mode_name: old_mode.name().to_string(),
                            source: "桌面控制台面板".to_string(),
                            result: e,
                        },
                    );
                }
            }
            IpcCommand::SetFanBoost { enabled } => {
                let _op_guard = mode_op_lock.lock().unwrap();
                let cur_mode = *current_mode.lock().unwrap();
                let old_boost = *fan_boost.lock().unwrap();
                crate::log_debug!("\n🖥️【面板指令】切换风扇强冷 (暴风散热) -> {}", enabled);
                let hw_res = profile_mgr.set_fan_boost(enabled, cur_mode).and_then(|msg| {
                    if !enabled && cur_mode == PerformanceMode::Custom {
                        let tuning_cfg = custom_tuning.lock().unwrap().clone();
                        tuning_mgr.apply_tuning(&tuning_cfg)?;
                        profile_mgr.apply_mode(PerformanceMode::Custom)?;
                    }
                    Ok(msg)
                });
                match hw_res {
                    Ok(msg) => {
                        *fan_boost.lock().unwrap() = enabled;
                        {
                            let mut cfg = app_config_storage.lock().unwrap();
                            cfg.fan_boost = enabled;
                            cfg.mark_dirty();
                        }
                        broadcast_event(
                            &clients,
                            &IpcEvent::FanBoostChanged {
                                success: true,
                                enabled,
                                message: msg,
                            },
                        );
                    }
                    Err(e) => {
                        let actual_boost = profile_mgr.get_fan_boost_status().unwrap_or(old_boost);
                        *fan_boost.lock().unwrap() = actual_boost;
                        if actual_boost != old_boost {
                            let mut cfg = app_config_storage.lock().unwrap();
                            cfg.fan_boost = actual_boost;
                            cfg.mark_dirty();
                        }
                        broadcast_event(
                            &clients,
                            &IpcEvent::FanBoostChanged {
                                success: false,
                                enabled: actual_boost,
                                message: e,
                            },
                        );
                    }
                }
            }
            IpcCommand::SetCustomMode { enabled } => {
                let _op_guard = mode_op_lock.lock().unwrap();
                let old_mode = *current_mode.lock().unwrap();
                let target = if enabled { PerformanceMode::Custom } else { PerformanceMode::Balanced };
                let refs = ModeRuntimeState {
                    current_mode: &current_mode,
                    fan_boost: &fan_boost,
                    turbo_sub_mode: &turbo_sub_mode,
                    custom_mode_enabled: &custom_mode_enabled,
                    custom_tuning: &custom_tuning,
                    app_config_storage: &app_config_storage,
                };
                if let Err(e) = apply_mode_transition(
                    &refs,
                    &profile_mgr,
                    &tuning_mgr,
                    target,
                    None,
                    &clients,
                    "桌面控制台面板",
                ) {
                    broadcast_event(
                        &clients,
                        &IpcEvent::ModeChanged {
                            success: false,
                            mode: old_mode.to_i32(),
                            mode_name: old_mode.name().to_string(),
                            source: "桌面控制台面板".to_string(),
                            result: e,
                        },
                    );
                }
            }
            IpcCommand::SetSilentTurbo { enabled } => {
                let _op_guard = mode_op_lock.lock().unwrap();
                let old_sub = *turbo_sub_mode.lock().unwrap();
                let sub_mode = if enabled { 0 } else { 1 };
                crate::log_debug!("\n🖥️【面板指令】设置静音狂暴模式 -> {}", enabled);
                match tuning_mgr.set_silent_turbo(enabled) {
                    Ok(_) => {
                        *turbo_sub_mode.lock().unwrap() = sub_mode;
                        {
                            let mut cfg = app_config_storage.lock().unwrap();
                            cfg.turbo_sub_mode = sub_mode;
                            cfg.mark_dirty();
                        }
                        broadcast_event(
                            &clients,
                            &IpcEvent::TurboSubModeChanged {
                                success: true,
                                sub_mode,
                                message: format!(
                                    "静音狂暴已{}",
                                    if enabled { "开启 (风扇转速限制 80% 压制啸叫)" } else { "关闭 (全速狂暴)" }
                                ),
                            },
                        );
                    }
                    Err(e) => {
                        broadcast_event(
                            &clients,
                            &IpcEvent::TurboSubModeChanged {
                                success: false,
                                sub_mode: old_sub,
                                message: e,
                            },
                        );
                    }
                }
            }
            IpcCommand::SetTurboSubMode { sub_mode } => {
                if sub_mode != 0 && sub_mode != 1 {
                    send_to_client(
                        &mut reply_stream,
                        &IpcEvent::Error {
                            action: "SetTurboSubMode".to_string(),
                            message: format!("无效的狂暴子模式: {}", sub_mode),
                        },
                    );
                    continue;
                }
                let _op_guard = mode_op_lock.lock().unwrap();
                let old_sub = *turbo_sub_mode.lock().unwrap();
                let is_silent = sub_mode == 0;
                crate::log_debug!(
                    "\n🖥️【面板指令】设置狂暴子模式 -> {}",
                    if is_silent { "静音狂暴 (限噪80W)" } else { "满血狂暴 (标准全速)" }
                );
                match tuning_mgr.set_silent_turbo(is_silent) {
                    Ok(_) => {
                        *turbo_sub_mode.lock().unwrap() = sub_mode;
                        {
                            let mut cfg = app_config_storage.lock().unwrap();
                            cfg.turbo_sub_mode = sub_mode;
                            cfg.mark_dirty();
                        }
                        let msg = if is_silent {
                            "已激活 [静音狂暴]：风扇转速限制 80% 压制啸叫，80W 功耗平稳输出".to_string()
                        } else {
                            "已恢复 [满血狂暴 (标准)]：解除转速限制，阶梯全油门散热".to_string()
                        };
                        broadcast_event(
                            &clients,
                            &IpcEvent::TurboSubModeChanged {
                                success: true,
                                sub_mode,
                                message: msg,
                            },
                        );
                    }
                    Err(e) => {
                        broadcast_event(
                            &clients,
                            &IpcEvent::TurboSubModeChanged {
                                success: false,
                                sub_mode: old_sub,
                                message: e,
                            },
                        );
                    }
                }
            }
            IpcCommand::SetRgbColor { r, g, b } => {
                crate::log_debug!("[面板指令] RGB 颜色 -> R:{} G:{} B:{}", r, g, b);
                match rgb_mgr.set_color(r, g, b) {
                    Ok(msg) => {
                        *rgb_power.lock().unwrap() = true;
                        *rgb_color.lock().unwrap() = (r, g, b);
                        let next_eff = {
                            let mut em = rgb_effect_mode.lock().unwrap();
                            if *em == 1 {
                                *em = 0;
                            }
                            *em
                        };
                        let bri = {
                            let mut b_lock = rgb_brightness.lock().unwrap();
                            if *b_lock == 0 {
                                *b_lock = 100;
                            }
                            *b_lock
                        };
                        {
                            let mut cfg = app_config_storage.lock().unwrap();
                            cfg.rgb_power = true;
                            cfg.rgb_r = r;
                            cfg.rgb_g = g;
                            cfg.rgb_b = b;
                            cfg.rgb_brightness = bri;
                            cfg.rgb_effect_mode = next_eff;
                            cfg.mark_dirty();
                        }
                        broadcast_event(
                            &clients,
                            &IpcEvent::RgbChanged {
                                success: true,
                                enabled: true,
                                r,
                                g,
                                b,
                                brightness: bri,
                                effect_mode: next_eff,
                                message: msg,
                            },
                        );
                    }
                    Err(e) => {
                        let old_on = *rgb_power.lock().unwrap();
                        let (or, og, ob) = *rgb_color.lock().unwrap();
                        let obri = *rgb_brightness.lock().unwrap();
                        let oeff = *rgb_effect_mode.lock().unwrap();
                        broadcast_event(
                            &clients,
                            &IpcEvent::RgbChanged {
                                success: false,
                                enabled: old_on,
                                r: or,
                                g: og,
                                b: ob,
                                brightness: obri,
                                effect_mode: oeff,
                                message: e,
                            },
                        );
                    }
                }
            }
            IpcCommand::SetRgbPower { enabled } => {
                crate::log_debug!("[面板指令] RGB 开关 -> {}", enabled);
                match rgb_mgr.set_power(enabled) {
                    Ok(msg) => {
                        *rgb_power.lock().unwrap() = enabled;
                        let bri = {
                            let mut b_lock = rgb_brightness.lock().unwrap();
                            if enabled && *b_lock == 0 {
                                *b_lock = 100;
                            }
                            *b_lock
                        };
                        {
                            let mut cfg = app_config_storage.lock().unwrap();
                            cfg.rgb_power = enabled;
                            cfg.rgb_brightness = bri;
                            cfg.mark_dirty();
                        }
                        let (r, g, b) = *rgb_color.lock().unwrap();
                        let eff = *rgb_effect_mode.lock().unwrap();
                        broadcast_event(
                            &clients,
                            &IpcEvent::RgbChanged {
                                success: true,
                                enabled,
                                r,
                                g,
                                b,
                                brightness: bri,
                                effect_mode: eff,
                                message: msg,
                            },
                        );
                    }
                    Err(e) => {
                        let old_on = *rgb_power.lock().unwrap();
                        let (or, og, ob) = *rgb_color.lock().unwrap();
                        let obri = *rgb_brightness.lock().unwrap();
                        let oeff = *rgb_effect_mode.lock().unwrap();
                        broadcast_event(
                            &clients,
                            &IpcEvent::RgbChanged {
                                success: false,
                                enabled: old_on,
                                r: or,
                                g: og,
                                b: ob,
                                brightness: obri,
                                effect_mode: oeff,
                                message: e,
                            },
                        );
                    }
                }
            }
            IpcCommand::SetRgbBrightness { percent } => {
                if percent > 100 {
                    send_to_client(
                        &mut reply_stream,
                        &IpcEvent::Error {
                            action: "SetRgbBrightness".to_string(),
                            message: format!("无效的亮度百分比: {} (有效范围 0..=100)", percent),
                        },
                    );
                    continue;
                }
                crate::log_debug!("[面板指令] RGB 亮度 -> {}%", percent);
                match rgb_mgr.set_brightness(percent) {
                    Ok(msg) => {
                        let is_on = percent > 0;
                        *rgb_brightness.lock().unwrap() = percent;
                        *rgb_power.lock().unwrap() = is_on;
                        {
                            let mut cfg = app_config_storage.lock().unwrap();
                            cfg.rgb_brightness = percent;
                            cfg.rgb_power = is_on;
                            cfg.mark_dirty();
                        }
                        let (r, g, b) = *rgb_color.lock().unwrap();
                        let eff = *rgb_effect_mode.lock().unwrap();
                        broadcast_event(
                            &clients,
                            &IpcEvent::RgbChanged {
                                success: true,
                                enabled: is_on,
                                r,
                                g,
                                b,
                                brightness: percent,
                                effect_mode: eff,
                                message: msg,
                            },
                        );
                    }
                    Err(e) => {
                        let old_on = *rgb_power.lock().unwrap();
                        let (or, og, ob) = *rgb_color.lock().unwrap();
                        let obri = *rgb_brightness.lock().unwrap();
                        let oeff = *rgb_effect_mode.lock().unwrap();
                        broadcast_event(
                            &clients,
                            &IpcEvent::RgbChanged {
                                success: false,
                                enabled: old_on,
                                r: or,
                                g: og,
                                b: ob,
                                brightness: obri,
                                effect_mode: oeff,
                                message: e,
                            },
                        );
                    }
                }
            }
            IpcCommand::SetRgbEffect { effect_mode } => {
                if !(0..=2).contains(&effect_mode) {
                    send_to_client(
                        &mut reply_stream,
                        &IpcEvent::Error {
                            action: "SetRgbEffect".to_string(),
                            message: format!("无效的灯效模式: {}", effect_mode),
                        },
                    );
                    continue;
                }
                crate::log_debug!("[面板指令] RGB 灯效 -> {}", effect_mode);
                let mode = RgbEffectMode::from_i32(effect_mode);
                match rgb_mgr.set_effect(mode) {
                    Ok(msg) => {
                        *rgb_effect_mode.lock().unwrap() = effect_mode;
                        *rgb_power.lock().unwrap() = true;
                        let bri = {
                            let mut b_lock = rgb_brightness.lock().unwrap();
                            if *b_lock == 0 {
                                *b_lock = 100;
                            }
                            *b_lock
                        };
                        {
                            let mut cfg = app_config_storage.lock().unwrap();
                            cfg.rgb_effect_mode = effect_mode;
                            cfg.rgb_power = true;
                            cfg.rgb_brightness = bri;
                            cfg.mark_dirty();
                        }
                        let (r, g, b) = *rgb_color.lock().unwrap();
                        broadcast_event(
                            &clients,
                            &IpcEvent::RgbChanged {
                                success: true,
                                enabled: true,
                                r,
                                g,
                                b,
                                brightness: bri,
                                effect_mode,
                                message: msg,
                            },
                        );
                    }
                    Err(e) => {
                        let old_on = *rgb_power.lock().unwrap();
                        let (or, og, ob) = *rgb_color.lock().unwrap();
                        let obri = *rgb_brightness.lock().unwrap();
                        let oeff = *rgb_effect_mode.lock().unwrap();
                        broadcast_event(
                            &clients,
                            &IpcEvent::RgbChanged {
                                success: false,
                                enabled: old_on,
                                r: or,
                                g: og,
                                b: ob,
                                brightness: obri,
                                effect_mode: oeff,
                                message: e,
                            },
                        );
                    }
                }
            }
            IpcCommand::SetBatteryLimit { mode } => {
                let Some(bat_m) = BatteryLimitMode::try_from_i32(mode) else {
                    send_to_client(
                        &mut reply_stream,
                        &IpcEvent::Error {
                            action: "SetBatteryLimit".to_string(),
                            message: format!("无效的电池养护模式: {}", mode),
                        },
                    );
                    continue;
                };
                let old_bat_m = *battery_mode.lock().unwrap();
                crate::log_debug!("\n🖥️【面板指令】设置电池养护模式 -> {}", bat_m.name());
                match BatteryManager::set_limit(bat_m) {
                    Ok(msg) => {
                        *battery_mode.lock().unwrap() = bat_m;
                        {
                            let mut cfg = app_config_storage.lock().unwrap();
                            cfg.battery_limit_mode = bat_m.to_i32();
                            cfg.mark_dirty();
                        }
                        let bat_info = BatteryManager::get_battery_info(bat_m);
                        broadcast_event(
                            &clients,
                            &IpcEvent::BatteryLimitChanged {
                                success: true,
                                mode: bat_m.to_i32(),
                                mode_name: bat_m.name().to_string(),
                                message: msg,
                                battery_info: bat_info,
                            },
                        );
                    }
                    Err(e) => {
                        let bat_info = BatteryManager::get_battery_info(old_bat_m);
                        broadcast_event(
                            &clients,
                            &IpcEvent::BatteryLimitChanged {
                                success: false,
                                mode: old_bat_m.to_i32(),
                                mode_name: old_bat_m.name().to_string(),
                                message: e,
                                battery_info: bat_info,
                            },
                        );
                    }
                }
            }
            IpcCommand::SetCustomTuning { config } => {
                if let Err(err_msg) = validate_custom_tuning(&config) {
                    broadcast_event(
                        &clients,
                        &IpcEvent::TuningResult {
                            success: false,
                            config: Some(config),
                            message: err_msg,
                        },
                    );
                    continue;
                }
                let _op_guard = mode_op_lock.lock().unwrap();
                crate::log_debug!(
                    "[面板指令] 应用自定义参数: PL1={}W, PL2={}W, PL4={}W, Boost={}W",
                    config.cpu_pl1, config.cpu_pl2, config.cpu_pl4, config.gpu_dynamic_boost
                );
                let refs = ModeRuntimeState {
                    current_mode: &current_mode,
                    fan_boost: &fan_boost,
                    turbo_sub_mode: &turbo_sub_mode,
                    custom_mode_enabled: &custom_mode_enabled,
                    custom_tuning: &custom_tuning,
                    app_config_storage: &app_config_storage,
                };
                match apply_mode_transition(
                    &refs,
                    &profile_mgr,
                    &tuning_mgr,
                    PerformanceMode::Custom,
                    Some(config.clone()),
                    &clients,
                    "自定义模式",
                ) {
                    Ok((_, tuning_msg)) => {
                        broadcast_event(
                            &clients,
                            &IpcEvent::TuningResult {
                                success: true,
                                config: Some(config),
                                message: tuning_msg,
                            },
                        );
                    }
                    Err(e) => {
                        broadcast_event(
                            &clients,
                            &IpcEvent::TuningResult {
                                success: false,
                                config: Some(config),
                                message: e,
                            },
                        );
                    }
                }
            }
            IpcCommand::SetFnLock { enabled } => {
                crate::log_debug!("\n🖥️【面板指令】切换 Fn 锁 -> {}", enabled);
                match LaptopSwitches::set_fn_lock(enabled) {
                    Ok(_) => {
                        {
                            let mut cfg = app_config_storage.lock().unwrap();
                            cfg.fn_lock = enabled;
                            cfg.mark_dirty();
                        }
                        broadcast_event(
                            &clients,
                            &IpcEvent::SwitchChanged {
                                success: true,
                                switch_name: "fn_lock".to_string(),
                                state: enabled,
                                message: format!("Fn 功能键锁定已{}", if enabled { "开启" } else { "关闭" }),
                            },
                        );
                    }
                    Err(e) => {
                        broadcast_event(
                            &clients,
                            &IpcEvent::SwitchChanged {
                                success: false,
                                switch_name: "fn_lock".to_string(),
                                state: LaptopSwitches::get_fn_lock(),
                                message: format!("设置失败: {}", e),
                            },
                        );
                    }
                }
            }
            IpcCommand::SetWinLock { locked } => {
                crate::log_debug!("\n🖥️【面板指令】切换 Win 键锁定 -> {}", locked);
                match LaptopSwitches::set_win_lock(locked) {
                    Ok(_) => {
                        {
                            let mut cfg = app_config_storage.lock().unwrap();
                            cfg.win_lock = locked;
                            cfg.mark_dirty();
                        }
                        broadcast_event(
                            &clients,
                            &IpcEvent::SwitchChanged {
                                success: true,
                                switch_name: "win_lock".to_string(),
                                state: locked,
                                message: format!("Windows 键已{}", if locked { "锁定 (游戏防误触)" } else { "解锁" }),
                            },
                        );
                    }
                    Err(e) => {
                        broadcast_event(
                            &clients,
                            &IpcEvent::SwitchChanged {
                                success: false,
                                switch_name: "win_lock".to_string(),
                                state: LaptopSwitches::get_win_lock(),
                                message: format!("设置失败: {}", e),
                            },
                        );
                    }
                }
            }
            IpcCommand::SetTouchpadDisable { disabled } => {
                crate::log_debug!("\n🖥️【面板指令】切换触控板状态 -> 禁用: {}", disabled);
                match LaptopSwitches::set_touchpad_disabled(disabled) {
                    Ok(_) => {
                        {
                            let mut cfg = app_config_storage.lock().unwrap();
                            cfg.touchpad_disabled = disabled;
                            cfg.mark_dirty();
                        }
                        broadcast_event(
                            &clients,
                            &IpcEvent::SwitchChanged {
                                success: true,
                                switch_name: "touchpad_disabled".to_string(),
                                state: disabled,
                                message: format!("触摸板已{}", if disabled { "禁用" } else { "启用" }),
                            },
                        );
                    }
                    Err(e) => {
                        broadcast_event(
                            &clients,
                            &IpcEvent::SwitchChanged {
                                success: false,
                                switch_name: "touchpad_disabled".to_string(),
                                state: LaptopSwitches::get_touchpad_disabled(),
                                message: format!("设置失败: {}", e),
                            },
                        );
                    }
                }
            }
            IpcCommand::SwitchGpuMode { to_direct } => {
                if let Err(err_msg) = authorize_privileged(cred) {
                    send_to_client(
                        &mut reply_stream,
                        &IpcEvent::Error {
                            action: "SwitchGpuMode".to_string(),
                            message: err_msg,
                        },
                    );
                    continue;
                }
                let target = if to_direct {
                    GpuOutputMode::Direct
                } else {
                    GpuOutputMode::Hybrid
                };
                crate::log_debug!("\n🖥️【显卡切换】收到请求切换为 -> {}", target.name());
                let (actual, cur_gpu_name, cur_gpu_code) = current_gpu_display(&dgpu_runtime_off);
                match GpuModeManager::switch_mode(target) {
                    Ok(m) => {
                        let pending_str = if target == actual {
                            None
                        } else {
                            Some(target.name().to_string())
                        };
                        *pending_gpu_mode.lock().unwrap() = pending_str.clone();
                        broadcast_event(
                            &clients,
                            &IpcEvent::GpuModeResult {
                                success: true,
                                current_mode: cur_gpu_name,
                                gpu_mode_code: cur_gpu_code,
                                pending_gpu_mode: pending_str,
                                message: m,
                            },
                        );
                    }
                    Err(e) => {
                        let pending = pending_gpu_mode.lock().unwrap().clone();
                        broadcast_event(
                            &clients,
                            &IpcEvent::GpuModeResult {
                                success: false,
                                current_mode: cur_gpu_name,
                                gpu_mode_code: cur_gpu_code,
                                pending_gpu_mode: pending,
                                message: e,
                            },
                        );
                    }
                }
            }
            IpcCommand::SetDgpuRuntimePower { power_on } => {
                crate::log_debug!("\n🖥️【显卡电源】切换独显运行时 ACPI 供电 -> 供电开启: {}", power_on);
                let pending = pending_gpu_mode.lock().unwrap().clone();
                match GpuModeManager::set_dgpu_runtime_power(power_on) {
                    Ok(m) => {
                        dgpu_runtime_off.store(!power_on, Ordering::SeqCst);
                        let (cur_str, code_str) = if power_on {
                            ("混合输出 (独显就绪)".to_string(), "hybrid".to_string())
                        } else {
                            ("纯核显省电 (独显断电)".to_string(), "integrated_only".to_string())
                        };
                        broadcast_event(
                            &clients,
                            &IpcEvent::GpuModeResult {
                                success: true,
                                current_mode: cur_str,
                                gpu_mode_code: code_str,
                                pending_gpu_mode: pending,
                                message: m,
                            },
                        );
                    }
                    Err(e) => {
                        let (_, cur_gpu_name, cur_gpu_code) = current_gpu_display(&dgpu_runtime_off);
                        broadcast_event(
                            &clients,
                            &IpcEvent::GpuModeResult {
                                success: false,
                                current_mode: cur_gpu_name,
                                gpu_mode_code: cur_gpu_code,
                                pending_gpu_mode: pending,
                                message: e,
                            },
                        );
                    }
                }
            }
            IpcCommand::InstallDrivers => {
                if let Err(err_msg) = authorize_privileged(cred) {
                    send_to_client(
                        &mut reply_stream,
                        &IpcEvent::Error {
                            action: "InstallDrivers".to_string(),
                            message: err_msg,
                        },
                    );
                    continue;
                }
                crate::log_debug!("\n🖥️【面板指令】收到驱动一键安装部署请求");
                let (success, msg) = match DriverManager::install_and_setup() {
                    Ok(m) => (true, m),
                    Err(e) => (false, e),
                };
                if success && !hotkey_connected.load(Ordering::SeqCst) {
                    let st = start_hotkey_listener(
                        Arc::clone(&clients),
                        Arc::clone(&mode_op_lock),
                        Arc::clone(&current_mode),
                        Arc::clone(&fan_boost),
                        Arc::clone(&turbo_sub_mode),
                        Arc::clone(&custom_mode_enabled),
                        Arc::clone(&custom_tuning),
                        Arc::clone(&app_config_storage),
                        Arc::clone(&profile_mgr),
                        Arc::clone(&tuning_mgr),
                    );
                    if matches!(st, HotkeyStatus::Connected(_)) {
                        hotkey_connected.store(true, Ordering::SeqCst);
                    }
                }
                let new_ds = DriverManager::check_status();
                {
                    let mut ds = driver_status.lock().unwrap();
                    *ds = new_ds.clone();
                }
                broadcast_event(
                    &clients,
                    &IpcEvent::DriverInstallResult {
                        success,
                        message: msg,
                        status: new_ds,
                    },
                );
            }
            IpcCommand::InstallAcpiPatches => {
                if let Err(err_msg) = authorize_privileged(cred) {
                    send_to_client(
                        &mut reply_stream,
                        &IpcEvent::Error {
                            action: "InstallAcpiPatches".to_string(),
                            message: err_msg,
                        },
                    );
                    continue;
                }
                crate::log_debug!("\n🖥️【ACPI补丁】收到一键安装硬件睡眠与无声修复补丁请求...");
                let (success, msg) = match AcpiPatchManager::install_all_patches() {
                    Ok(m) => (true, m),
                    Err(e) => (false, e),
                };
                let st = AcpiPatchManager::check_status();
                broadcast_event(
                    &clients,
                    &IpcEvent::AcpiPatchResult {
                        success,
                        message: msg,
                        status: st,
                    },
                );
            }
            IpcCommand::RollbackAcpiPatches => {
                if let Err(err_msg) = authorize_privileged(cred) {
                    send_to_client(
                        &mut reply_stream,
                        &IpcEvent::Error {
                            action: "RollbackAcpiPatches".to_string(),
                            message: err_msg,
                        },
                    );
                    continue;
                }
                crate::log_debug!("\n🖥️【ACPI补丁】收到一键回滚补丁请求...");
                let (success, msg) = match AcpiPatchManager::rollback_patches() {
                    Ok(m) => (true, m),
                    Err(e) => (false, e),
                };
                let st = AcpiPatchManager::check_status();
                broadcast_event(
                    &clients,
                    &IpcEvent::AcpiPatchResult {
                        success,
                        message: msg,
                        status: st,
                    },
                );
            }
            IpcCommand::InstallHibernateFix => {
                if let Err(err_msg) = authorize_privileged(cred) {
                    send_to_client(
                        &mut reply_stream,
                        &IpcEvent::Error {
                            action: "InstallHibernateFix".to_string(),
                            message: err_msg,
                        },
                    );
                    continue;
                }
                crate::log_debug!("\n🖥️【休眠防黑屏】收到一键加固 S4 磁盘休眠唤醒防黑屏全链路请求...");
                let (success, msg) = match HibernateManager::install_hibernate_fix() {
                    Ok(m) => (true, m),
                    Err(e) => (false, e),
                };
                let st = HibernateManager::check_status();
                broadcast_event(
                    &clients,
                    &IpcEvent::HibernateFixResult {
                        success,
                        message: msg,
                        status: st,
                    },
                );
            }
            IpcCommand::RollbackHibernateFix => {
                if let Err(err_msg) = authorize_privileged(cred) {
                    send_to_client(
                        &mut reply_stream,
                        &IpcEvent::Error {
                            action: "RollbackHibernateFix".to_string(),
                            message: err_msg,
                        },
                    );
                    continue;
                }
                crate::log_debug!("\n🖥️【休眠防黑屏】收到回滚休眠配置请求...");
                let (success, msg) = match HibernateManager::rollback_hibernate_fix() {
                    Ok(m) => (true, m),
                    Err(e) => (false, e),
                };
                let st = HibernateManager::check_status();
                broadcast_event(
                    &clients,
                    &IpcEvent::HibernateFixResult {
                        success,
                        message: msg,
                        status: st,
                    },
                );
            }
            IpcCommand::ExitAndRestoreHardware => {
                if let Err(err_msg) = authorize_privileged(cred) {
                    send_to_client(
                        &mut reply_stream,
                        &IpcEvent::Error {
                            action: "ExitAndRestoreHardware".to_string(),
                            message: err_msg,
                        },
                    );
                    continue;
                }
                flush_pending_config();
                restore_hardware_independent_mode();
                let ack = IpcEvent::ShutdownAck {
                    success: true,
                    message: "硬件脱机还原完毕，守护服务即将退出".to_string(),
                };
                send_to_client(&mut reply_stream, &ack);
                broadcast_event(&clients, &ack);
                request_shutdown();
                break;
            }
            IpcCommand::GetStatus => {
                let cur = *current_mode.lock().unwrap();
                let is_boost = *fan_boost.lock().unwrap();
                let sub_m = *turbo_sub_mode.lock().unwrap();
                let is_rgb_on = *rgb_power.lock().unwrap();
                let (r, g, b) = *rgb_color.lock().unwrap();
                let rgb_bri = *rgb_brightness.lock().unwrap();
                let rgb_eff = *rgb_effect_mode.lock().unwrap();
                let bat_m = *battery_mode.lock().unwrap();
                let tuning_val = custom_tuning.lock().unwrap().clone();
                let ds_val = {
                    let fresh = DriverManager::check_status();
                    let mut ds_lock = driver_status.lock().unwrap();
                    *ds_lock = fresh.clone();
                    fresh
                };
                let is_custom_on = *custom_mode_enabled.lock().unwrap();
                let (_, cur_gpu_name, cur_gpu_code) = current_gpu_display(&dgpu_runtime_off);
                let pending_gpu = pending_gpu_mode.lock().unwrap().clone();

                let status = IpcEvent::FullStatus {
                    mode: cur.to_i32(),
                    turbo_sub_mode: sub_m,
                    custom_mode_enabled: is_custom_on,
                    fan_boost: is_boost,
                    fn_lock: LaptopSwitches::get_fn_lock(),
                    win_lock: LaptopSwitches::get_win_lock(),
                    touchpad_disabled: LaptopSwitches::get_touchpad_disabled(),
                    rgb_power: is_rgb_on,
                    rgb_r: r,
                    rgb_g: g,
                    rgb_b: b,
                    rgb_brightness: rgb_bri,
                    rgb_effect_mode: rgb_eff,
                    battery_limit_mode: bat_m.to_i32(),
                    battery_info: BatteryManager::get_battery_info(bat_m),
                    tuning: tuning_val,
                    gpu_mode: cur_gpu_name,
                    gpu_mode_code: cur_gpu_code,
                    pending_gpu_mode: pending_gpu,
                    driver_status: ds_val,
                    acpi_patch_status: AcpiPatchManager::check_status(),
                    hibernate_status: HibernateManager::check_status(),
                };
                broadcast_event(&clients, &status);
            }
            IpcCommand::WakeupGui => {
                crate::log_debug!("\n🖥️【唤醒指令】收到唤醒前端 UI 界面请求，广播唤醒事件");
                broadcast_event(&clients, &IpcEvent::WakeupRequested);
            }
        }
    }
}

fn broadcast_event(clients: &Arc<Mutex<Vec<UnixStream>>>, event: &IpcEvent) {
    let Ok(json_str) = serde_json::to_string(event) else { return };
    let msg = format!("{}\n", json_str);

    let mut list = clients.lock().unwrap();
    list.retain_mut(|client| {
        let _ = client.set_write_timeout(Some(Duration::from_millis(50)));
        client.write_all(msg.as_bytes()).is_ok()
    });
}

pub fn restore_hardware_independent_mode() {
    crate::log_info!("[Daemon] 执行硬件脱机还原...");

    let tuning_mgr = TuningManager::new();
    let profile_mgr = ProfileManager::new();

    log_restore_step("silent_turbo", tuning_mgr.set_silent_turbo(false));
    log_restore_step("custom_mode", tuning_mgr.enable_custom_mode(false));
    log_restore_step(
        "fan_boost",
        profile_mgr.set_fan_boost(false, PerformanceMode::Balanced).map(|_| ()),
    );
    log_restore_step("win_lock", LaptopSwitches::force_unlock_win_key());
    log_restore_step("touchpad", LaptopSwitches::set_touchpad_disabled(false));
    log_restore_step("fn_lock", LaptopSwitches::set_fn_lock(false));
    TuningManager::reset_gpu_offsets();
    if GpuModeManager::detect_current_mode() == GpuOutputMode::Hybrid {
        log_restore_step(
            "dgpu_runtime_power",
            GpuModeManager::set_dgpu_runtime_power(true).map(|_| ()),
        );
    }

    use crate::ec::{EcInterface, registers};
    let ec = EcInterface::new();
    log_restore_step("ap_oem_offline", ec.write(registers::ADDR_AP_OEM, registers::FLAG_AP_OEM_OFFLINE));
    crate::log_debug!("[Daemon] 硬件独立模式还原完毕 (0x0741=0x00)");
}

#[cfg(test)]
mod tests {
    use super::validate_custom_tuning;
    use crate::tuning::CustomTuningConfig;

    #[test]
    fn custom_tuning_power_order_is_validated() {
        let mut cfg = CustomTuningConfig::default();
        assert!(validate_custom_tuning(&cfg).is_ok());

        cfg.cpu_pl1 = 120;
        cfg.cpu_pl2 = 100;
        assert!(validate_custom_tuning(&cfg).is_err());

        cfg.cpu_pl1 = 80;
        cfg.cpu_pl2 = 140;
        cfg.cpu_pl4 = 130;
        assert!(validate_custom_tuning(&cfg).is_err());
    }
}
