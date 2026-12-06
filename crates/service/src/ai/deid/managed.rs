#![allow(clippy::wildcard_imports)]
use super::*;

pub(super) const DEID_BREAKER_COOLDOWN: Duration = Duration::from_mins(1);
pub(super) const DEID_SPAWN_BACKOFF_BASE: Duration = Duration::from_mins(1);
pub(super) const DEID_SPAWN_BACKOFF_MAX: Duration = Duration::from_mins(10);
pub(super) const DEID_LISTEN_GRACE: Duration = Duration::from_secs(30);
pub(super) const DEID_LOAD_HANG_CAP: Duration = Duration::from_mins(6);
pub(super) const DEID_DEGRADED_RESTART_AFTER: Duration = Duration::from_secs(90);
pub(super) const DEID_HARD_FAIL_GRACE: Duration = Duration::from_secs(20);
pub(super) const DEID_DETECT_RETRY_BUDGET: Duration = Duration::from_secs(45);
pub(super) const DEID_DETECT_CHUNK_CHARS: usize = 150_000;
pub(super) const DEID_CHUNK_SOFT_WINDOW: usize = 4_096;
pub(super) const DEID_LOG_ROTATE_BYTES: u64 = 2 * 1024 * 1024;
pub(super) const DEID_UNHEALTHY_RESTART_STREAK: u32 = 2;

/// 默认关闭启动时热预热：仅在首次缓存未命中或显式配置时按需拉起。
pub(crate) const DEFAULT_DEID_EAGER_WARMUP: bool = false;

/// 判断启动时是否执行热预热；默认 `false`，可用 `MAILBOX_DEID_EAGER_WARMUP=1` 开启。
pub(crate) fn eager_warmup_enabled() -> bool {
    std::env::var("MAILBOX_DEID_EAGER_WARMUP")
        .ok()
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        || DEFAULT_DEID_EAGER_WARMUP
}

/// 托管进程/断路器共享状态（进程内单例）。
pub(super) struct DeidRuntime {
    pub(super) child: Option<(std::process::Child, std::time::Instant)>,
    pub(super) spawn_not_before: Option<std::time::Instant>,
    pub(super) spawn_streak: u32,
    pub(super) breaker: HashMap<String, (std::time::Instant, AppError)>,
    pub(super) degraded_since: Option<std::time::Instant>,
    pub(super) health_fail_streak: u32,
}

pub(super) fn deid_runtime() -> &'static Mutex<DeidRuntime> {
    static RUNTIME: OnceLock<Mutex<DeidRuntime>> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        Mutex::new(DeidRuntime {
            child: None,
            spawn_not_before: None,
            spawn_streak: 0,
            breaker: HashMap::new(),
            degraded_since: None,
            health_fail_streak: 0,
        })
    })
}

pub(super) fn deid_breaker_reject(base_url: &str) -> Option<AppError> {
    let mut rt = deid_runtime().lock().ok()?;
    let now = std::time::Instant::now();
    rt.breaker.retain(|_, (until, _)| *until > now);
    rt.breaker.get(base_url).map(|(_, error)| error.clone())
}

pub(crate) fn deid_breaker_open(base_url: &str) -> bool {
    deid_breaker_reject(base_url).is_some()
}

pub(super) fn note_deid_failure(base_url: &str, error: AppError) {
    if let Ok(mut rt) = deid_runtime().lock() {
        rt.breaker.insert(
            base_url.to_owned(),
            (std::time::Instant::now() + DEID_BREAKER_COOLDOWN, error),
        );
    }
}

pub(super) fn note_deid_ready(base_url: &str) {
    if let Ok(mut rt) = deid_runtime().lock() {
        rt.breaker.remove(base_url);
        rt.spawn_streak = 0;
        rt.degraded_since = None;
        rt.health_fail_streak = 0;
    }
}

pub(super) fn deid_breaker_reset() {
    if let Ok(mut rt) = deid_runtime().lock() {
        rt.breaker.clear();
        rt.health_fail_streak = 0;
    }
}

pub(super) fn spawn_backoff(streak: u32) -> Duration {
    let shift = streak.saturating_sub(1).min(4);
    DEID_SPAWN_BACKOFF_BASE
        .checked_mul(1 << shift)
        .unwrap_or(DEID_SPAWN_BACKOFF_MAX)
        .min(DEID_SPAWN_BACKOFF_MAX)
}

pub(super) struct EnsureFailure {
    pub(super) permanent: bool,
    pub(super) code: &'static str,
    pub(super) message: String,
}

fn ensure_err(message: impl Into<String>, permanent: bool) -> EnsureFailure {
    EnsureFailure {
        permanent,
        code: "DEID_UNAVAILABLE",
        message: message.into(),
    }
}

fn ensure_err_code(message: impl Into<String>, code: &'static str) -> EnsureFailure {
    EnsureFailure {
        permanent: true,
        code,
        message: message.into(),
    }
}

/// 确保回环 deid-server 已运行（支持孤儿认领、外来端口占用防误杀、加载超时重启）。
pub(super) fn ensure_deid_server(deid: &mailbox_core::DeidConfig) -> Result<(), EnsureFailure> {
    let (_, port) = managed_proc::deid_base_url_host_port(&deid.base_url);
    let (child_state, child_pid) = {
        let Ok(mut rt) = deid_runtime().lock() else {
            return Err(ensure_err("deid 托管状态锁损坏", false));
        };
        rt.child
            .as_mut()
            .map_or((None, None), |(child, spawned_at)| {
                let spawned_at = *spawned_at;
                let pid = child.id();
                match child.try_wait() {
                    Ok(None) => (Some(Ok(spawned_at)), Some(pid)),
                    Ok(Some(status)) => (Some(Err(format!("{status}"))), Some(pid)),
                    Err(error) => (Some(Err(format!("try_wait: {error}"))), Some(pid)),
                }
            })
    };
    let orphan_pid = managed_proc::managed_pid_alive();
    let mut our_pids: Vec<u32> = Vec::new();
    if matches!(child_state, Some(Ok(_)))
        && let Some(pid) = child_pid
    {
        our_pids.push(pid);
    }
    if let Some(opid) = orphan_pid {
        our_pids.push(opid);
    }
    let port_listening = managed_proc::deid_port_listening(deid);
    let listen_table = if port_listening || child_pid.is_some() || orphan_pid.is_some() {
        managed_proc::tcp_listen_table()
    } else {
        Vec::new()
    };
    let target_listeners: Vec<u32> = listen_table
        .iter()
        .filter_map(|(pid, p)| (*p == port).then_some(*pid))
        .collect();
    let listens_target = |pid: Option<u32>| pid.is_some_and(|pid| target_listeners.contains(&pid));
    let streak = {
        let Ok(mut rt) = deid_runtime().lock() else {
            return Err(ensure_err("deid 托管状态锁损坏", false));
        };
        if target_listeners.is_empty() && !port_listening {
            rt.health_fail_streak = 0;
        } else {
            rt.health_fail_streak = rt.health_fail_streak.saturating_add(1);
        }
        rt.health_fail_streak
    };
    if (port_listening || !target_listeners.is_empty())
        && (target_listeners.is_empty()
            || target_listeners.iter().any(|pid| !our_pids.contains(pid)))
    {
        if matches!(child_state, Some(Ok(_))) {
            eprintln!("[deid] 端口 {port} 有外来监听者，放弃本进程预热中的 child");
            terminate_managed_server();
        }
        return Err(ensure_err_code(
            format!(
                "端口 {port} 被其他进程占用且 health 不可用；请更换 deid.base_url 端口或停止占用进程后重试"
            ),
            "DEID_PORT_OCCUPIED",
        ));
    }
    if let Some(Ok(spawned_at)) = child_state {
        if port_listening || listens_target(child_pid) {
            if spawned_at.elapsed() >= DEID_LISTEN_GRACE && streak >= DEID_UNHEALTHY_RESTART_STREAK
            {
                eprintln!("[deid] 托管服务监听中但 health 持续失败，重启托管进程");
                terminate_managed_server();
                return spawn_managed_server(deid);
            }
        } else if spawned_at.elapsed() >= DEID_LOAD_HANG_CAP {
            eprintln!("[deid] 托管服务加载超时未监听，重启托管进程");
            terminate_managed_server();
            return spawn_managed_server(deid);
        }
        return Ok(());
    }
    if let Some(opid) = orphan_pid {
        if port_listening || listens_target(Some(opid)) {
            if streak >= DEID_UNHEALTHY_RESTART_STREAK {
                eprintln!("[deid] 托管孤儿服务监听中但 health 持续失败，重启托管进程");
                terminate_managed_server();
                return spawn_managed_server(deid);
            }
        } else {
            let stale = listen_table.iter().any(|(pid, _)| *pid == opid)
                || managed_proc::managed_pid_age().is_some_and(|age| age >= DEID_LOAD_HANG_CAP);
            if stale {
                eprintln!("[deid] 托管孤儿服务与当前端口不符或加载挂死，重启托管进程");
                terminate_managed_server();
                return spawn_managed_server(deid);
            }
        }
        return Ok(());
    }
    spawn_managed_server(deid)
}

fn spawn_managed_server(deid: &mailbox_core::DeidConfig) -> Result<(), EnsureFailure> {
    let Ok(mut rt) = deid_runtime().lock() else {
        return Err(ensure_err("deid 托管状态锁损坏", false));
    };
    if rt
        .spawn_not_before
        .is_some_and(|instant| instant > std::time::Instant::now())
    {
        return Ok(());
    }
    let exe = managed_proc::locate_deid_server(deid).map_err(|error| ensure_err(error, true))?;
    managed_proc::ensure_managed_token().map_err(|error| ensure_err(error, false))?;
    let toml_path =
        managed_proc::write_managed_config(deid, &exe).map_err(|error| ensure_err(error, true))?;
    match managed_proc::spawn_deid_process(&exe, &toml_path) {
        Ok(child) => {
            let pid = child.id();
            rt.spawn_not_before = Some(std::time::Instant::now() + DEID_SPAWN_BACKOFF_BASE);
            rt.child = Some((child, std::time::Instant::now()));
            drop(rt);
            if let Some(path) = managed_proc::managed_pid_path() {
                let _ = std::fs::write(&path, pid.to_string());
            }
            Ok(())
        }
        Err(message) => {
            rt.spawn_not_before = Some(std::time::Instant::now() + Duration::from_secs(15));
            Err(ensure_err(message, false))
        }
    }
}

pub(super) fn maybe_restart_degraded_managed() {
    let restart = {
        let Ok(mut rt) = deid_runtime().lock() else {
            return;
        };
        let since = *rt
            .degraded_since
            .get_or_insert_with(std::time::Instant::now);
        since.elapsed() >= DEID_DEGRADED_RESTART_AFTER
    };
    if !restart {
        return;
    }
    if terminate_managed_server() {
        eprintln!("[deid] 托管服务持续降级，重启以重新加载模型");
        if let Ok(mut rt) = deid_runtime().lock() {
            rt.degraded_since = None;
        }
    }
}

/// 应用启动钩子：默认 `eager_warmup = false`，仅当显式开启热预热时后台拉起脱敏服务。
pub(crate) fn spawn_deid_server_if_enabled() {
    if !eager_warmup_enabled() {
        return;
    }
    let Ok(config) = AppConfig::load_default() else {
        return;
    };
    if !config.deid.enabled {
        return;
    }
    std::thread::spawn(move || {
        if let Err(failure) = ensure_deid_server(&config.deid) {
            eprintln!("[deid] 托管服务拉起失败: {}", failure.message);
        }
    });
}
