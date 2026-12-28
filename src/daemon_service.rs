// Author: Aut520 <aut@autkc.com>
// Repository: https://github.com/Aut520/rmechrevo
// License: GPL-3.0

use crate::device::Device;
use crate::hotkeys::HotkeyListener;
use crate::ipc::{
    IPC_MAX_LINE_BYTES, IPC_SOCKET_DIR, IPC_SOCKET_PATH, IpcCommand, IpcEvent, Request, Response,
    decode_request,
};
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::Shutdown;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::thread;
use std::time::Duration;
use std::time::Instant;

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
        eprintln!(
            "错误：rmechrevo-daemon 需要 root 权限运行 (sudo systemctl start rmechrevo-daemon)"
        );
        std::process::exit(1);
    }

    SHUTDOWN_REQUESTED.store(false, Ordering::SeqCst);
    unsafe {
        libc::signal(
            libc::SIGINT,
            handle_exit_signal as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGTERM,
            handle_exit_signal as *const () as libc::sighandler_t,
        );
    }

    run_daemon_server()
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
    static LOOKUPS: Mutex<()> = Mutex::new(());
    let _guard = LOOKUPS.lock().unwrap_or_else(|e| e.into_inner());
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
            if missing_action && user_in_groups(cred.uid, cred.gid, &["sudo", "wheel"]) {
                return Ok(());
            }
            Err("Polkit 权限校验未通过，已拒绝执行系统级操作".to_string())
        }
        Err(_) => {
            if user_in_groups(cred.uid, cred.gid, &["sudo", "wheel"]) {
                Ok(())
            } else {
                Err("权限不足，仅管理员组成员可执行该系统级操作".to_string())
            }
        }
    }
}

fn bind_listener() -> std::io::Result<UnixListener> {
    fs::create_dir_all(IPC_SOCKET_DIR)?;
    if Path::new(IPC_SOCKET_PATH).exists() {
        if UnixStream::connect(IPC_SOCKET_PATH).is_ok() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AddrInUse,
                "守护服务已在运行",
            ));
        }
        fs::remove_file(IPC_SOCKET_PATH)?;
    }

    let socket_gid = lookup_group_gid("rmechrevo")
        .or_else(|| lookup_group_gid("sudo"))
        .or_else(|| lookup_group_gid("wheel"));

    if let Some(gid) = socket_gid {
        if let Ok(c_dir) = CString::new(IPC_SOCKET_DIR) {
            if unsafe { libc::chown(c_dir.as_ptr(), 0, gid) } != 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        fs::set_permissions(IPC_SOCKET_DIR, fs::Permissions::from_mode(0o750))?;
    } else {
        fs::set_permissions(IPC_SOCKET_DIR, fs::Permissions::from_mode(0o700))?;
    }

    let listener = UnixListener::bind(IPC_SOCKET_PATH)?;
    if let Some(gid) = socket_gid {
        if let Ok(c_path) = CString::new(IPC_SOCKET_PATH) {
            if unsafe { libc::chown(c_path.as_ptr(), 0, gid) } != 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        fs::set_permissions(IPC_SOCKET_PATH, fs::Permissions::from_mode(0o660))?;
    } else {
        fs::set_permissions(IPC_SOCKET_PATH, fs::Permissions::from_mode(0o600))?;
    }
    listener.set_nonblocking(true)?;
    crate::log_info!("[Daemon] IPC 就绪: {}", IPC_SOCKET_PATH);

    Ok(listener)
}

type ClientId = u64;
type Clients = HashMap<ClientId, UnixStream>;

enum Job {
    Command(ClientId, Request, String),
    Error(ClientId, Response),
    Closed(ClientId),
    Hotkey,
}

fn read_client(id: ClientId, stream: UnixStream, cred: PeerCred, tx: SyncSender<Job>) {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    loop {
        line.clear();
        let size = match (&mut reader)
            .take(IPC_MAX_LINE_BYTES as u64)
            .read_line(&mut line)
        {
            Ok(n) if n > 0 => n,
            _ => break,
        };
        if size == IPC_MAX_LINE_BYTES && !line.ends_with('\n') {
            let _ = tx.send(Job::Error(
                id,
                Response::error(None, "IPC", "指令过长".into()),
            ));
            break;
        }
        if line.trim().is_empty() {
            continue;
        }
        let job = match decode_request(line.trim()) {
            Err(err) => Job::Error(id, err),
            Ok((request, action)) => {
                if matches!(
                    request.command,
                    IpcCommand::InstallDrivers
                        | IpcCommand::SwitchGpuMode { .. }
                        | IpcCommand::ExitAndRestoreHardware
                ) {
                    if let Err(err) = authorize_privileged(cred) {
                        if tx
                            .send(Job::Error(
                                id,
                                Response::error(request.request_id, &action, err),
                            ))
                            .is_err()
                        {
                            break;
                        }
                        continue;
                    }
                }
                Job::Command(id, request, action)
            }
        };
        if tx.send(job).is_err() {
            break;
        }
    }
    let _ = tx.send(Job::Closed(id));
}

fn send(stream: &mut UnixStream, reply: &Response) -> bool {
    match reply.line() {
        Ok(bytes) if stream.write_all(&bytes).is_ok() => true,
        _ => {
            let _ = stream.shutdown(Shutdown::Both);
            false
        }
    }
}
fn reply(clients: &mut Clients, id: ClientId, response: Response) {
    if let Some(stream) = clients.get_mut(&id) {
        send(stream, &response);
    }
}
fn broadcast(clients: &mut Clients, exclude: Option<ClientId>, event: IpcEvent) {
    let msg = Response {
        event,
        request_id: None,
    };
    for (&id, stream) in clients.iter_mut() {
        if Some(id) != exclude {
            send(stream, &msg);
        }
    }
}
fn deliver(
    clients: &mut Clients,
    owner: ClientId,
    request_id: Option<String>,
    mut events: Vec<IpcEvent>,
) {
    let Some(last) = events.pop() else {
        return;
    };
    for event in events {
        broadcast(clients, None, event);
    }
    if !matches!(
        last,
        IpcEvent::FullStatus { .. } | IpcEvent::FanSpeeds { .. }
    ) {
        broadcast(clients, Some(owner), last.clone());
    }
    reply(
        clients,
        owner,
        Response {
            event: last,
            request_id,
        },
    );
}

fn attach_hotkeys(tx: &SyncSender<Job>) {
    if HotkeyListener::running() {
        return;
    }
    let notify = tx.clone();
    let _ = HotkeyListener::start(move || {
        let _ = notify.try_send(Job::Hotkey);
    });
}

fn accept(
    listener: &UnixListener,
    id: ClientId,
    tx: &SyncSender<Job>,
    clients: &mut Clients,
    device: &mut Device,
) -> std::io::Result<()> {
    let (mut stream, _) = listener.accept()?;
    stream.set_nonblocking(false)?;
    let Some(cred) = get_peer_cred(&stream).filter(|cred| is_connection_authorized(*cred)) else {
        return Ok(());
    };
    stream.set_write_timeout(Some(Duration::from_millis(150)))?;
    let reader = stream.try_clone()?;
    if !send(
        &mut stream,
        &Response {
            request_id: None,
            event: device.snapshot(false),
        },
    ) {
        return Ok(());
    }
    let worker = tx.clone();
    thread::Builder::new()
        .name(format!("ipc-{id}"))
        .spawn(move || read_client(id, reader, cred, worker))?;
    clients.insert(id, stream);
    Ok(())
}

pub fn run_daemon_server() -> Result<(), Box<dyn std::error::Error>> {
    let listener = bind_listener()?;
    crate::drivers::DriverManager::load_kernel_modules();
    let (tx, rx) = mpsc::sync_channel(128);
    attach_hotkeys(&tx);
    let mut device = Device::new();
    let mut clients = Clients::new();
    let mut next_client = 0;
    let mut last_save = Instant::now();
    let mut last_listener_check = Instant::now();
    let mut hotkey_ready = HotkeyListener::running();
    let mut exiting = None;
    // 客户端线程仅解析及授权，所有设备操作、状态提交与退出还原都在此线程执行。
    while !SHUTDOWN_REQUESTED.load(Ordering::Acquire) {
        match accept(&listener, next_client, &tx, &mut clients, &mut device) {
            Ok(()) => next_client += 1,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => crate::log_error!("连接错误：{e}"),
        }
        if last_save.elapsed() >= Duration::from_secs(5) {
            if let Err(e) = device.flush() {
                crate::log_error!("保存配置失败：{e}");
            }
            last_save = Instant::now();
        }
        if last_listener_check.elapsed() >= Duration::from_secs(3) {
            let lost = hotkey_ready && !HotkeyListener::running();
            attach_hotkeys(&tx);
            let ready = HotkeyListener::running();
            if ready != hotkey_ready || lost {
                device.update_driver();
                if !clients.is_empty() {
                    broadcast(&mut clients, None, device.snapshot(false));
                }
                hotkey_ready = ready;
            }
            last_listener_check = Instant::now();
        }
        let Ok(job) = rx.recv_timeout(Duration::from_millis(40)) else {
            continue;
        };
        if SHUTDOWN_REQUESTED.load(Ordering::Acquire) {
            break;
        }
        match job {
            Job::Closed(id) => {
                clients.remove(&id);
                match device.disconnect(id) {
                    Ok(Some(event)) => broadcast(&mut clients, None, event),
                    Err(e) => {
                        crate::log_error!("断开连接后恢复临时模式失败：{e}");
                        if !clients.is_empty() {
                            broadcast(&mut clients, None, device.snapshot(false));
                        }
                    }
                    _ => {}
                }
            }
            Job::Hotkey => match device.hotkey() {
                Ok(event) => broadcast(&mut clients, None, event),
                Err(message) => broadcast(
                    &mut clients,
                    None,
                    IpcEvent::Error {
                        action: "Hotkey".into(),
                        message,
                    },
                ),
            },
            Job::Error(id, err) => reply(&mut clients, id, err),
            Job::Command(id, request, action) => {
                if !clients.contains_key(&id) {
                    continue;
                }
                if matches!(request.command, IpcCommand::ExitAndRestoreHardware) {
                    exiting = Some((id, request.request_id));
                    break;
                }
                match device.execute(id, request.command) {
                    Ok(events) => deliver(&mut clients, id, request.request_id, events),
                    Err(err) => reply(
                        &mut clients,
                        id,
                        Response::error(request.request_id, &action, err),
                    ),
                }
            }
        }
    }
    drop(listener);
    let result = device.restore_hardware_independent_mode();
    if let Err(e) = &result {
        crate::log_error!("硬件还原未完整完成：{e}");
    }
    if let Some((id, request_id)) = exiting {
        let event = IpcEvent::ShutdownAck {
            success: result.is_ok(),
            message: result
                .err()
                .unwrap_or_else(|| "已还原硬件，守护服务即将退出".into()),
        };
        reply(&mut clients, id, Response { request_id, event });
    }
    for stream in clients.values() {
        let _ = stream.shutdown(Shutdown::Both);
    }
    let _ = fs::remove_file(IPC_SOCKET_PATH);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_receipt_and_unrelated_broadcast_have_different_ids() {
        let (a, mut ar) = UnixStream::pair().unwrap();
        let (b, mut br) = UnixStream::pair().unwrap();
        let mut clients = HashMap::from([(1, a), (2, b)]);
        deliver(
            &mut clients,
            1,
            Some("r7".into()),
            vec![IpcEvent::FanBoostChanged {
                success: true,
                enabled: true,
                message: "ok".into(),
            }],
        );
        deliver(
            &mut clients,
            2,
            Some("r8".into()),
            vec![IpcEvent::FanSpeeds {
                cpu: Some(2000),
                gpu: None,
            }],
        );
        drop(clients);
        let read = |s: &mut UnixStream| {
            BufReader::new(s)
                .lines()
                .map(|l| {
                    serde_json::from_str::<Response>(&l.unwrap())
                        .unwrap()
                        .request_id
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(read(&mut ar), vec![Some("r7".into())]);
        assert_eq!(read(&mut br), vec![None, Some("r8".into())]);
    }
    #[test]
    fn custom_tuning_power_order_is_validated() {
        let mut cfg = crate::tuning::CustomTuningConfig::default();
        assert!(cfg.validate().is_ok());
        cfg.cpu_pl1 = 120;
        cfg.cpu_pl2 = 100;
        assert!(cfg.validate().is_err());
        cfg.cpu_pl1 = 80;
        cfg.cpu_pl2 = 140;
        cfg.cpu_pl4 = 130;
        assert!(cfg.validate().is_err());
    }
}
