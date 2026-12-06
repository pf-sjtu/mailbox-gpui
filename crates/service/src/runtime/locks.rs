use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};

const WAKEUP_FILE: &str = "runtime.wakeup";
static WAKEUP_HANDLER: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// 注册收到有效 `SHOW <token>` 唤醒请求时的主窗唤起回调（默认指向托盘按需显示）。
pub(crate) fn register_wakeup_handler(handler: impl Fn() + Send + Sync + 'static) {
    let _ = WAKEUP_HANDLER.set(Box::new(handler));
}

fn open_instance_lock(paths: &AppPaths) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(paths.config_dir().join("runtime.lock"))
}

/// 主实例文件锁。作用域结束时自动释放。
pub type InstanceLockGuard = std::fs::File;

pub(crate) fn lock_instance_without_wakeup() -> Option<InstanceLockGuard> {
    let paths = AppPaths::default_paths().ok()?;
    paths.ensure_config_dir().ok()?;
    let file = open_instance_lock(&paths).ok()?;
    file.try_lock().ok()?;
    Some(file)
}

pub(crate) fn lock_instance(open_message: Option<Uuid>) -> Option<InstanceLockGuard> {
    let paths = AppPaths::default_paths().ok()?;
    paths.ensure_config_dir().ok()?;
    let file = open_instance_lock(&paths).ok()?;
    let wakeup_path = paths.config_dir().join(WAKEUP_FILE);
    if file.try_lock().is_err() {
        let _ = notify_wakeup_file(&wakeup_path, open_message);
        return None;
    }
    let _ = start_wakeup_listener_on(&wakeup_path, |open_message| {
        if let Some(message) = open_message {
            crate::notifications::open::enqueue_open(message);
            return;
        }
        if let Some(handler) = WAKEUP_HANDLER.get() {
            handler();
        } else {
            crate::tray::request_wakeup_main_window();
        }
    });
    Some(file)
}

pub(crate) fn start_wakeup_listener_on(
    wakeup_path: &std::path::Path,
    on_show: impl Fn(Option<Uuid>) + Send + Sync + 'static,
) -> std::io::Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    let token = Uuid::new_v4().simple().to_string();
    std::fs::write(wakeup_path, format!("{port} {token}\n"))?;
    let callback = Arc::new(on_show);
    std::thread::Builder::new()
        .name("runtime-wakeup".to_owned())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                let mut reader = BufReader::new(stream.take(128));
                let mut line = String::new();
                if reader.read_line(&mut line).is_ok()
                    && let Some(command) = parse_wakeup_command(&line, &token)
                {
                    callback(match command {
                        WakeupCommand::Show => None,
                        WakeupCommand::OpenMessage(message) => Some(message),
                    });
                }
            }
        })?;
    Ok(port)
}

#[derive(Debug, PartialEq, Eq)]
enum WakeupCommand {
    Show,
    OpenMessage(Uuid),
}

fn parse_wakeup_command(line: &str, token: &str) -> Option<WakeupCommand> {
    let mut fields = line.strip_suffix('\n')?.split_ascii_whitespace();
    if fields.next()? != "SHOW" || fields.next()? != token {
        return None;
    }
    let message = match fields.next() {
        Some(id) => WakeupCommand::OpenMessage(Uuid::parse_str(id).ok().filter(|id| !id.is_nil())?),
        None => WakeupCommand::Show,
    };
    fields.next().is_none().then_some(message)
}

pub(crate) fn notify_wakeup_file(
    wakeup_path: &std::path::Path,
    open_message: Option<Uuid>,
) -> bool {
    let Ok(raw) = std::fs::read_to_string(wakeup_path) else {
        return false;
    };
    let mut parts = raw.split_whitespace();
    let Some(port) = parts.next().and_then(|p| p.parse::<u16>().ok()) else {
        return false;
    };
    let Some(token) = parts.next() else {
        return false;
    };
    send_wakeup_command(port, token, open_message)
}

pub(crate) fn send_wakeup_command(port: u16, token: &str, open_message: Option<Uuid>) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(1)) else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    let command = open_message.map_or_else(
        || format!("SHOW {token}\n"),
        |message| format!("SHOW {token} {message}\n"),
    );
    stream
        .write_all(command.as_bytes())
        .and_then(|()| stream.flush())
        .is_ok()
}

pub(crate) fn discovery_due(account: Uuid) -> bool {
    discovery_due_at(account, Instant::now())
}

fn discovery_due_at(account: Uuid, now: Instant) -> bool {
    NEXT_DISCOVERY
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .map_or(true, |due| {
            due.get(&account).is_none_or(|deadline| now >= *deadline)
        })
}

pub(crate) fn mark_discovered(account: Uuid) {
    schedule_discovery(account, Duration::from_mins(30));
}

pub(crate) fn defer_discovery(account: Uuid) {
    schedule_discovery(account, Duration::from_mins(5));
}

fn schedule_discovery(account: Uuid, delay: Duration) {
    if let Ok(mut due) = NEXT_DISCOVERY
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
    {
        due.insert(account, Instant::now() + delay);
    }
}

/// 后台账户 lane：收信/回写/正文共享同一个网络通道。
pub(crate) async fn acquire_account(account: Uuid) -> Result<OwnedSemaphorePermit, String> {
    lane(&LANES, account)?
        .acquire_owned()
        .await
        .map_err(|_| "RUNTIME_STOPPED".to_owned())
}

/// 前台账户 lane：用户点开的正文/手动发信走这条，不被后台整轮同步阻塞。
pub(crate) async fn acquire_account_foreground(
    account: Uuid,
) -> Result<OwnedSemaphorePermit, String> {
    lane(&LANES_FOREGROUND, account)?
        .acquire_owned()
        .await
        .map_err(|_| "RUNTIME_STOPPED".to_owned())
}

/// 定时发送只检查当前可用性，忙账户留待下轮，不占住其他账户的扫描。
pub(crate) fn try_acquire_account(account: Uuid) -> Result<Option<OwnedSemaphorePermit>, String> {
    match lane(&LANES, account)?.try_acquire_owned() {
        Ok(permit) => Ok(Some(permit)),
        Err(tokio::sync::TryAcquireError::NoPermits) => Ok(None),
        Err(tokio::sync::TryAcquireError::Closed) => Err("RUNTIME_STOPPED".to_owned()),
    }
}

fn lane(
    slots: &'static OnceLock<Mutex<HashMap<Uuid, Arc<Semaphore>>>>,
    account: Uuid,
) -> Result<Arc<Semaphore>, String> {
    let lanes = slots.get_or_init(|| Mutex::new(HashMap::new()));
    Ok({
        let mut lanes = lanes
            .lock()
            .map_err(|_| "RUNTIME_STATE_POISONED".to_owned())?;
        lanes.retain(|_, lane| Arc::strong_count(lane) > 1 || lane.available_permits() == 0);
        Arc::clone(
            lanes
                .entry(account)
                .or_insert_with(|| Arc::new(Semaphore::new(1))),
        )
    })
}

/// 后台网络闸：收信、写回回放、账户验证、AI 正文拉取。
pub(crate) async fn acquire_network_background() -> Result<OwnedSemaphorePermit, String> {
    crate::network_policy::require_network_access_str()?;
    NETWORK
        .get_or_init(|| Arc::new(Semaphore::new(NETWORK_BACKGROUND_PERMITS)))
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| "RUNTIME_STOPPED".to_owned())
}

/// 前台网络闸：与后台分开计数，后台满载时仍可立即打开正文/发信。
pub(crate) async fn acquire_network_foreground() -> Result<OwnedSemaphorePermit, String> {
    crate::network_policy::require_network_access_str()?;
    NETWORK_FOREGROUND
        .get_or_init(|| Arc::new(Semaphore::new(NETWORK_FOREGROUND_PERMITS)))
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| "RUNTIME_STOPPED".to_owned())
}

/// 前台成对许可：先账户 lane 再网络闸（与后台同序申请，避免交叉死锁）。
pub(crate) async fn acquire_foreground(
    account: Uuid,
) -> Result<(OwnedSemaphorePermit, OwnedSemaphorePermit), String> {
    let lane = acquire_account_foreground(account).await?;
    let network = acquire_network_foreground().await?;
    Ok((lane, network))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn directory_retry_delay_distinguishes_a_failure_from_a_success() {
        let account = Uuid::new_v4();
        let started = Instant::now();
        assert!(discovery_due(account));
        defer_discovery(account);
        assert!(!discovery_due_at(account, started + Duration::from_mins(4)));
        assert!(discovery_due_at(account, started + Duration::from_mins(6)));
        mark_discovered(account);
        assert!(!discovery_due_at(
            account,
            started + Duration::from_mins(29)
        ));
        assert!(discovery_due_at(account, started + Duration::from_mins(31)));
    }

    #[test]
    fn loopback_wakeup_accepts_valid_token_and_rejects_wrong_token() {
        let dir = tempfile::tempdir().expect("tempdir");
        let wakeup_path = dir.path().join("runtime.wakeup");
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_cb = Arc::clone(&hits);
        let port = start_wakeup_listener_on(&wakeup_path, move |_| {
            hits_cb.fetch_add(1, Ordering::SeqCst);
        })
        .expect("listener starts");

        // 错误口令不得触发唤醒
        assert!(send_wakeup_command(port, "invalid-token", None));
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        // 有效口令（模拟第二实例读取 runtime.wakeup 并发送 SHOW <token>\n）触发唤醒
        assert!(notify_wakeup_file(&wakeup_path, None));
        for _ in 0..20 {
            if hits.load(Ordering::SeqCst) == 1 {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn wakeup_command_can_carry_only_one_uuid_after_token() {
        let message = Uuid::new_v4();
        assert_eq!(
            parse_wakeup_command("SHOW key\n", "key"),
            Some(WakeupCommand::Show)
        );
        assert_eq!(
            parse_wakeup_command(&format!("SHOW key {message}\n"), "key"),
            Some(WakeupCommand::OpenMessage(message))
        );
        assert_eq!(
            parse_wakeup_command(&format!("SHOW old {message}\n"), "key"),
            None
        );
        assert_eq!(
            parse_wakeup_command(&format!("SHOW key {message} extra\n"), "key"),
            None
        );
    }
}
