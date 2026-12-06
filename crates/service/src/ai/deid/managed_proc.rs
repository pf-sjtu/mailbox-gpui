#![allow(clippy::wildcard_imports)]
use super::*;

pub(super) fn poll_managed_child_exit() -> Option<String> {
    let mut rt = deid_runtime().lock().ok()?;
    let (child, _) = rt.child.as_mut()?;
    let Ok(Some(status)) = child.try_wait() else {
        return None;
    };
    let pid = child.id();
    rt.child = None;
    rt.spawn_streak = rt.spawn_streak.saturating_add(1);
    rt.spawn_not_before = Some(std::time::Instant::now() + spawn_backoff(rt.spawn_streak));
    clear_managed_pid_if(pid);
    Some(format!("{status}"))
}

pub(super) fn managed_pid_path() -> Option<std::path::PathBuf> {
    AppPaths::default_paths()
        .ok()
        .map(|paths| paths.config_dir().join("deid-server.pid"))
}

pub(super) fn managed_pid_alive() -> Option<u32> {
    let path = managed_pid_path()?;
    let cleanup = |path: &std::path::Path| {
        let _ = std::fs::remove_file(path);
        None
    };
    match std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok())
    {
        Some(pid) if process_is_deid_server(pid) => Some(pid),
        _ => cleanup(&path),
    }
}

pub(super) fn managed_pid_age() -> Option<Duration> {
    std::fs::metadata(managed_pid_path()?)
        .ok()
        .and_then(|meta| meta.modified().ok())
        .and_then(|modified| modified.elapsed().ok())
}

fn clear_managed_pid_if(pid: u32) {
    if let Some(path) = managed_pid_path()
        && let Ok(text) = std::fs::read_to_string(&path)
        && text.trim().parse::<u32>().ok() == Some(pid)
    {
        let _ = std::fs::remove_file(&path);
    }
}

#[cfg(target_os = "windows")]
fn process_is_deid_server(pid: u32) -> bool {
    mailbox_windows_events::process_has_image_name(pid, std::ffi::OsStr::new("deid-server.exe"))
}

#[cfg(not(target_os = "windows"))]
fn process_is_deid_server(_pid: u32) -> bool {
    false
}

/// 结束「我们托管的」deid-server：本进程 child 句柄优先，其次 pid 文件声明的孤儿。
/// 托盘退出、应用锁屏或配置变更时调用。
pub(crate) fn terminate_managed_server() -> bool {
    let mut killed = false;
    if let Ok(mut rt) = deid_runtime().lock() {
        if let Some((mut child, _)) = rt.child.take() {
            killed = child.kill().is_ok();
            let _ = child.wait();
        }
        rt.degraded_since = None;
        rt.spawn_not_before = None;
    }
    if let Some(pid) = managed_pid_alive() {
        killed |= terminate_pid(pid);
        if let Some(path) = managed_pid_path() {
            let _ = std::fs::remove_file(path);
        }
    }
    killed
}

#[cfg(target_os = "windows")]
fn terminate_pid(pid: u32) -> bool {
    mailbox_windows_events::terminate_process_with_image_name(
        pid,
        std::ffi::OsStr::new("deid-server.exe"),
    )
}

#[cfg(not(target_os = "windows"))]
fn terminate_pid(_pid: u32) -> bool {
    false
}

pub(super) fn deid_probe_addrs(base_url: &str) -> Vec<std::net::SocketAddr> {
    let (host, port) = deid_base_url_host_port(base_url);
    let bare = host.trim_matches(['[', ']']);
    let ip = if bare.eq_ignore_ascii_case("localhost") {
        std::net::IpAddr::from([127, 0, 0, 1])
    } else if let Ok(ip) = bare.parse::<std::net::IpAddr>() {
        ip
    } else {
        return Vec::new();
    };
    vec![std::net::SocketAddr::new(ip, port)]
}

pub(super) fn deid_port_listening(deid: &mailbox_core::DeidConfig) -> bool {
    if crate::network_policy::require_network_access().is_err() {
        return false;
    }
    deid_probe_addrs(&deid.base_url)
        .iter()
        .any(|addr| std::net::TcpStream::connect_timeout(addr, Duration::from_millis(400)).is_ok())
}

#[cfg(target_os = "windows")]
pub(super) fn tcp_listen_table() -> Vec<(u32, u16)> {
    mailbox_windows_events::tcp_listeners()
}

#[cfg(not(target_os = "windows"))]
pub(super) fn tcp_listen_table() -> Vec<(u32, u16)> {
    Vec::new()
}

pub(super) fn managed_log_path() -> Option<std::path::PathBuf> {
    AppPaths::default_paths()
        .ok()
        .map(|paths| paths.config_dir().join("deid-server.log"))
}

pub(super) fn managed_log_hint() -> String {
    managed_log_path().map_or_else(
        || "deid-server.log".to_owned(),
        |path| path.display().to_string(),
    )
}

pub(super) fn managed_log_tail() -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Some(path) = managed_log_path() else {
        return "(无日志)".to_owned();
    };
    let Ok(meta) = std::fs::metadata(&path) else {
        return "(无日志)".to_owned();
    };
    let tail_bytes = 16 * 1024u64;
    let Ok(mut file) = std::fs::File::open(&path) else {
        return "(无日志)".to_owned();
    };
    let offset = meta.len().saturating_sub(tail_bytes);
    if file.seek(SeekFrom::Start(offset)).is_err() {
        return "(读取失败)".to_owned();
    }
    let mut buf = Vec::new();
    if file.take(tail_bytes).read_to_end(&mut buf).is_err() {
        return "(读取失败)".to_owned();
    }
    let text = strip_ansi(&String::from_utf8_lossy(&buf));
    let tail: String = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join(" | ");
    if tail.is_empty() {
        "(日志为空)".to_owned()
    } else {
        tail.chars().take(500).collect()
    }
}

pub(super) fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            if chars.next() == Some('[') {
                for inner in chars.by_ref() {
                    if ('@'..='~').contains(&inner) {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(ch);
    }
    out
}

pub(super) fn deid_base_url_host_port(base_url: &str) -> (String, u16) {
    let rest = base_url.split("://").nth(1).unwrap_or(base_url);
    let authority = rest.split('/').next().unwrap_or(rest);
    if let Some(inner) = authority.strip_prefix('[')
        && let Some(end) = inner.find(']')
    {
        let host = inner[..end].to_owned();
        let port = inner[end + 1..]
            .strip_prefix(':')
            .and_then(|p| p.parse().ok())
            .unwrap_or(8765);
        return (host, port);
    }
    if let Some((host, port_str)) = authority.rsplit_once(':')
        && let Ok(port) = port_str.parse()
    {
        return (host.to_owned(), port);
    }
    (authority.to_owned(), 8765)
}

pub(super) fn locate_deid_server(
    deid: &mailbox_core::DeidConfig,
) -> Result<std::path::PathBuf, String> {
    locate_deid_server_for_executable(deid, std::env::current_exe)
}

pub(super) fn locate_deid_server_for_executable(
    deid: &mailbox_core::DeidConfig,
    executable: impl FnOnce() -> std::io::Result<std::path::PathBuf>,
) -> Result<std::path::PathBuf, String> {
    if let Some(path) = deid.server_path.as_deref().map(str::trim)
        && !path.is_empty()
    {
        let path = std::path::PathBuf::from(path);
        return if path.is_file() {
            Ok(path)
        } else {
            Err(format!("deid.server_path {} 不存在", path.display()))
        };
    }
    let executable = executable().map_err(|error| format!("无法定位当前程序: {error}"))?;
    #[cfg(windows)]
    if let Some(server) = super::portable::locate(&executable)? {
        return Ok(server);
    }
    let exe_dir = executable
        .parent()
        .ok_or_else(|| "无法定位 mailbox-app.exe 所在目录".to_owned())?;
    for candidate in [
        exe_dir.join("deid").join("deid-server.exe"),
        exe_dir.join("deid-server.exe"),
    ] {
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    Err(format!(
        "未找到 deid-server.exe（已检查 {}/deid/ 与同级目录）",
        exe_dir.display()
    ))
}

pub(super) fn ensure_managed_token() -> Result<(), String> {
    AppSecretStore
        .with_exclusive(|| {
            let target = deid_token_target();
            if AppSecretStore.get_secret(&target)?.is_none() {
                let token = format!("deid-{}", Uuid::new_v4().simple());
                AppSecretStore.set_secret(&target, &token)?;
            }
            Ok(())
        })
        .and_then(std::convert::identity)
        .map_err(|error| format!("deid token 初始化失败: {error}"))
}

pub(super) fn write_managed_config(
    deid: &mailbox_core::DeidConfig,
    exe: &std::path::Path,
) -> Result<std::path::PathBuf, String> {
    let (bind, port) = deid_base_url_host_port(&deid.base_url);
    let config_dir = AppPaths::default_paths()
        .map_err(|error| format!("解析配置目录失败: {error}"))?
        .config_dir();
    std::fs::create_dir_all(&config_dir).map_err(|error| format!("创建配置目录失败: {error}"))?;
    let model_dir = exe
        .parent()
        .map(|dir| dir.join("models"))
        .filter(|dir| dir.is_dir());
    let model_line = model_dir.map_or_else(String::new, |dir| {
        format!("model_dir = '{}'\n", dir.display())
    });
    let min_score = deid.min_score.trim();
    let min_score = if min_score.is_empty() {
        "0.5"
    } else {
        min_score
    };
    let require_npu = !deid.allow_degraded;
    let content = format!(
        "# mailbox 托管 deid-server 配置（自动生成，勿手改）\nbind = '{bind}'\nport = {port}\ntoken_source = 'keyring'\n{model_line}model_suffix = ''\nrequire_npu = {require_npu}\nmin_score = {min_score}\n"
    );
    let path = config_dir.join("deid-managed.toml");
    std::fs::write(&path, content).map_err(|error| format!("写托管配置失败: {error}"))?;
    Ok(path)
}

pub(super) fn spawn_deid_process(
    exe: &std::path::Path,
    toml: &std::path::Path,
) -> Result<std::process::Child, String> {
    crate::network_policy::require_network_access_str()?;
    let log_path =
        managed_log_path().unwrap_or_else(|| std::path::PathBuf::from("deid-server.log"));
    if std::fs::metadata(&log_path).is_ok_and(|meta| meta.len() > DEID_LOG_ROTATE_BYTES) {
        let _ = std::fs::rename(&log_path, log_path.with_extension("prev.log"));
    }
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|error| format!("打开 deid-server.log 失败: {error}"))?;
    let log_err = log
        .try_clone()
        .map_err(|error| format!("复制日志句柄失败: {error}"))?;
    let mut command = std::process::Command::new(exe);
    command
        .arg("--config")
        .arg(toml)
        .stdin(std::process::Stdio::null())
        .stdout(log)
        .stderr(log_err);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
        .spawn()
        .map_err(|error| format!("spawn deid-server 失败: {error}"))
}
