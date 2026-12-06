use super::*;
use mailbox_backends::{IdleReconnectState, ImapIdleOutcome, ImapIdlePolicy};
use std::ops::AsyncFn;

/// IMAP IDLE 固定续约周期（10 分钟），在接收循环外计算 deadline 避免帧到达导致计时漂移。
pub(crate) const IDLE_RENEW_INTERVAL: Duration = Duration::from_mins(10);

pub(crate) fn next_idle_renew_deadline(entered_at: Instant) -> Instant {
    entered_at + IDLE_RENEW_INTERVAL
}

/// 每账户 Inbox IDLE 长连接任务注册表。
pub(crate) static IDLE_TASKS: OnceLock<Mutex<HashMap<Uuid, IdleHandle>>> = OnceLock::new();
/// IDLE 失败退出后的冷却窗口：防「轮询成功→再试 IDLE→再失败」抖动。
static IDLE_COOLDOWN: OnceLock<Mutex<HashMap<Uuid, Instant>>> = OnceLock::new();
/// 存活 IDLE 任务的 account → inbox folder 映射；调度惰性判断据此抑制 due 扫描（不读库）。
static IDLE_INBOX: OnceLock<Mutex<HashMap<Uuid, Uuid>>> = OnceLock::new();

/// IDLE 任务句柄：`cancel` 置位 + `wake` 戳醒使等待/退避可即时中断，`task` 用于存活判定。
pub(crate) struct IdleHandle {
    pub(crate) cancel: Arc<AtomicBool>,
    pub(crate) wake: Arc<Notify>,
    pub(crate) task: tokio::task::JoinHandle<()>,
}

/// IDLE 一轮所需的已解析上下文（客户端 + 凭据 + Inbox mailbox）。
struct IdleContext {
    client: mailbox_backends::AsyncImapClient,
    username: String,
    secret: String,
    secret_kind: mailbox_core::ImapAuthKind,
    mailbox: String,
    folder_id: Uuid,
}

pub(crate) fn idle_tasks() -> &'static Mutex<HashMap<Uuid, IdleHandle>> {
    IDLE_TASKS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 该账户是否有存活的 Inbox IDLE 任务（用于抑制轮询 due）。
pub(crate) fn idle_alive(account: Uuid) -> bool {
    idle_tasks().lock().is_ok_and(|tasks| {
        tasks.get(&account).is_some_and(|handle| {
            !handle.cancel.load(Ordering::Acquire) && !handle.task.is_finished()
        })
    })
}

fn idle_inbox_map() -> &'static Mutex<HashMap<Uuid, Uuid>> {
    IDLE_INBOX.get_or_init(|| Mutex::new(HashMap::new()))
}

#[cfg(test)]
pub(crate) fn idle_inbox_map_for_test() -> &'static Mutex<HashMap<Uuid, Uuid>> {
    idle_inbox_map()
}

/// 调度惰性判断：due 条目是否被存活 IDLE 抑制（该账户的 Inbox 由推送覆盖）。
pub(crate) fn idle_suppressed_due(account: Uuid, folder: Option<Uuid>) -> bool {
    let Some(folder) = folder else {
        return false;
    };
    idle_alive(account)
        && idle_inbox_map()
            .lock()
            .is_ok_and(|map| map.get(&account) == Some(&folder))
}

/// `ImapSmtp` 账户 Inbox 同步成功后调用；已存活或条件不满足时幂等跳过。
///
/// 仅在 runtime `LocalSet` 内调用（`run_job` 终态）；未初始化 supervisor 时直接返回。
pub(crate) fn maybe_start(account: Uuid) {
    if SUPERVISOR.get().is_none()
        || crate::app_lock_blocks_background_work()
        || !idle_auto_sync_enabled()
    {
        return;
    }
    if start_idle_task(
        account,
        prepare_idle,
        idle_auto_sync_enabled,
        crate::app_lock_blocks_background_work,
    ) {
        diagnostic_stage(account, "idle_start");
    }
}

fn start_idle_task(
    account: Uuid,
    prepare: impl AsyncFn(Uuid) -> Result<IdleContext, String> + 'static,
    auto_sync_enabled: impl Fn() -> bool + 'static,
    app_locked: impl Fn() -> bool + 'static,
) -> bool {
    let Ok(mut tasks) = idle_tasks().lock() else {
        return false;
    };
    // 取消立即停止抑制轮询，但连接退出前要保留槽位，避免快速重开形成重叠会话。
    if tasks
        .get(&account)
        .is_some_and(|handle| !handle.task.is_finished())
    {
        return false;
    }
    if IDLE_COOLDOWN
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .is_ok_and(|cooldown| {
            cooldown
                .get(&account)
                .is_some_and(|until| *until > Instant::now())
        })
    {
        return false;
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let wake = Arc::new(Notify::new());
    let task = tokio::task::spawn_local(idle_task(
        account,
        Arc::clone(&cancel),
        Arc::clone(&wake),
        prepare,
        auto_sync_enabled,
        app_locked,
    ));
    tasks.insert(account, IdleHandle { cancel, wake, task });
    true
}

/// 停止某账户的 IDLE 任务（账户移除/凭据失效/偏好关闭时调用）；cancel + wake 即时中断等待与退避。
pub(crate) fn stop_account(account: Uuid) {
    if let Ok(tasks) = idle_tasks().lock() {
        if let Some(handle) = tasks.get(&account) {
            handle.cancel.store(true, Ordering::Release);
            handle.wake.notify_one();
        }
        if let Ok(mut map) = idle_inbox_map().lock() {
            map.remove(&account);
        }
    }
}

/// 清空 IDLE 冷却（网络恢复时调用：冷却多由断网期间的连续失败触发）。
pub(crate) fn clear_cooldowns() {
    if let Ok(mut cooldown) = IDLE_COOLDOWN
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
    {
        cooldown.clear();
    }
}

/// 停止所有 IDLE 任务（应用锁、`auto_sync` 关闭、退出时调用）。
pub(crate) fn stop_all() {
    if let Ok(tasks) = idle_tasks().lock() {
        for handle in tasks.values() {
            handle.cancel.store(true, Ordering::Release);
            handle.wake.notify_one();
        }
        if let Ok(mut map) = idle_inbox_map().lock() {
            map.clear();
        }
    }
}

/// 解析 IDLE 一轮所需的上下文；失败返回可归类错误字符串。
async fn prepare_idle(account: Uuid) -> Result<IdleContext, String> {
    use crate::sync_commands::{
        build_imap_client, load_account, load_or_infer_server_config, login_username,
        resolve_imap_credentials_fresh,
    };
    let database = crate::database::service().map_err(|e| e.to_string())?;
    let account_row = database
        .read(move |store| Ok(load_account(store, account)))
        .await
        .map_err(|e| e.to_string())??;
    if account_row.protocol != ProtocolKind::ImapSmtp {
        return Err("IDLE_UNSUPPORTED_PROTOCOL".to_owned());
    }
    let setup = account_row.clone();
    let (server_config, client) = database
        .write(move |store| {
            Ok((|| -> Result<_, String> {
                let config = load_or_infer_server_config(store, &setup)?;
                let client = build_imap_client(account, &config, store)?;
                Ok((config, client))
            })())
        })
        .await
        .map_err(|e| e.to_string())??;
    let username = login_username(&account_row, &server_config);
    let credential_account = account_row.clone();
    let credentials = tokio::task::spawn_blocking(move || {
        resolve_imap_credentials_fresh(account, &credential_account)
    })
    .await
    .map_err(|_| "CREDENTIAL_WORKER_FAILED".to_owned())??;
    let inbox = database
        .read(move |store| {
            Ok(store
                .list_remote_folders(account)?
                .into_iter()
                .find(|f| f.special_use == Some(SpecialUse::Inbox)))
        })
        .await
        .map_err(|e| e.to_string())?;
    let Some(inbox) = inbox else {
        return Err("IMAP_INBOX_MISSING".to_owned());
    };
    Ok(IdleContext {
        client,
        username,
        secret: credentials.secret,
        secret_kind: credentials.secret_kind,
        mailbox: inbox.path.clone(),
        folder_id: inbox.id,
    })
}

/// Inbox 推送到达：为该夹入队一个自动增量任务（走既有同步路径与账户锁）。
fn wake_inbox_sync(account: Uuid, folder_id: Uuid) {
    let _ = enqueue(
        AccountSyncRequestDto {
            account_id: account.to_string(),
            lookback_days: Some(30),
            history_backfill: false,
            folder_id: Some(folder_id.to_string()),
            folder_ids: None,
        },
        None,
        0,
        JobTrigger::Automatic,
    );
    diagnostic_stage(account, "idle_wake_sync");
}

/// 退出 IDLE 时确保该夹立刻回到轮询 due，避免收信空窗。
fn mark_folder_due_now(account: Uuid, folder_id: Uuid) {
    if let Ok(mut due) = NEXT_DUE.get_or_init(|| Mutex::new(HashMap::new())).lock() {
        due.insert((account, Some(folder_id)), Instant::now());
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "IDLE 主循环的重连、取消与冷却状态转移须保持单函数可审查"
)]
async fn idle_task(
    account: Uuid,
    cancel: Arc<AtomicBool>,
    wake: Arc<Notify>,
    prepare: impl AsyncFn(Uuid) -> Result<IdleContext, String>,
    auto_sync_enabled: impl Fn() -> bool,
    app_locked: impl Fn() -> bool,
) {
    let policy = ImapIdlePolicy::default();
    let mut failures = IdleReconnectState::new();
    let mut inbox_folder: Option<Uuid> = None;
    // 失败/不支持导致的退出置冷却（取消与正常路径不置）。
    let mut cooldown_on_exit = false;
    loop {
        if cancel.load(Ordering::Acquire) || app_locked() || !auto_sync_enabled() {
            break;
        }
        let prepared = tokio::select! {
            biased;
            () = wake.notified() => break,
            prepared = prepare(account) => prepared,
        };
        let context = match prepared {
            Ok(context) => context,
            Err(error) => {
                // 认证类错误直接退出（NeedsAuth 由同步路径的终态机迁移）；
                // 其余按指数退避重试，连续失败收敛为轮询。
                if authentication_rejected(&error) {
                    break;
                }
                if matches!(
                    error.as_str(),
                    "IDLE_UNSUPPORTED_PROTOCOL" | "IMAP_INBOX_MISSING"
                ) {
                    cooldown_on_exit = true;
                    break;
                }
                failures.record_failure();
                if failures.consecutive_failures >= 5 {
                    cooldown_on_exit = true;
                    break;
                }
                let plan = policy.recovery_plan(failures, jitter_ratio());
                // 退避可中断：cancel/wake 立即回到循环头退出，不睡满整个窗口。
                tokio::select! {
                    () = tokio::time::sleep(plan.reconnect_after) => {}
                    () = wake.notified() => {}
                }
                continue;
            }
        };
        inbox_folder = Some(context.folder_id);
        if let Ok(_tasks) = idle_tasks().lock() {
            if cancel.load(Ordering::Acquire) {
                break;
            }
            if let Ok(mut map) = idle_inbox_map().lock() {
                map.insert(account, context.folder_id);
            }
        }
        let should_stop = || cancel.load(Ordering::Acquire) || app_locked();
        diagnostic_stage(account, "idle_wait");
        let renew_deadline = next_idle_renew_deadline(Instant::now());
        let wait_budget = renew_deadline.saturating_duration_since(Instant::now());
        let hard_deadline = tokio::time::Instant::from_std(renew_deadline + Duration::from_secs(5));
        let outcome = tokio::select! {
            biased;
            // 取消先于就绪的网络操作，连接随 future drop 立即关闭。
            () = wake.notified() => break,
            outcome = context.client.idle_wait_once(
                &context.username,
                &context.secret,
                &context.mailbox,
                context.secret_kind,
                wait_budget,
                should_stop,
            ) => outcome,
            () = tokio::time::sleep_until(hard_deadline) => Ok(ImapIdleOutcome::Timeout),
        };
        if cancel.load(Ordering::Acquire) {
            break;
        }
        match outcome {
            Ok(ImapIdleOutcome::Notified) => {
                failures.record_success();
                wake_inbox_sync(account, context.folder_id);
            }
            // Timeout / 手动中止：续约重进 IDLE；若是取消源触发则由下一轮开头退出。
            Ok(ImapIdleOutcome::Timeout) => failures.record_success(),
            Err(error) => {
                let message = error.to_string();
                if authentication_rejected(&message) {
                    // 坏凭据：退出让轮询路径接管并触发 NeedsAuth/60min 退避。
                    break;
                }
                failures.record_failure();
                if failures.consecutive_failures >= 5 {
                    cooldown_on_exit = true;
                    break;
                }
                let plan = policy.recovery_plan(failures, jitter_ratio());
                tokio::select! {
                    () = tokio::time::sleep(plan.reconnect_after) => {}
                    () = wake.notified() => {}
                }
            }
        }
    }
    diagnostic_stage(account, "idle_stop");
    if cooldown_on_exit
        && !cancel.load(Ordering::Acquire)
        && let Ok(mut cooldown) = IDLE_COOLDOWN
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
    {
        cooldown.insert(account, Instant::now() + Duration::from_mins(30));
    }
    if let Some(folder_id) = inbox_folder {
        mark_folder_due_now(account, folder_id);
    }
    // 自摘除与抑制映射清理同一判定：仅当注册表中没有接管的新任务时才摘除
    // 自己的 handle 与 inbox 映射（cancel Arc 同一）；被新任务取代时两者都留给新任务。
    if let Ok(mut tasks) = idle_tasks().lock() {
        let superseded = tasks
            .get(&account)
            .is_some_and(|handle| !Arc::ptr_eq(&handle.cancel, &cancel));
        if !superseded {
            tasks.remove(&account);
            if let Ok(mut map) = idle_inbox_map().lock() {
                map.remove(&account);
            }
        }
    }
    if inbox_folder.is_some() {
        wake_periodic_loop();
    }
}

fn idle_auto_sync_enabled() -> bool {
    AppConfig::load_default()
        .ok()
        .and_then(|config| config.sync)
        .is_some_and(|preference| preference.auto_sync_enabled)
}

/// 轻量伪随机 jitter（±20%），避免多账户同时重连。
fn jitter_ratio() -> f64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    (f64::from(nanos % 400) - 200.0) / 1000.0
}

#[cfg(all(test, feature = "pop3-loopback-fixture"))]
#[path = "tests_idle_loopback.rs"]
mod tests_idle_loopback;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_renew_deadline_stays_anchored_to_ten_minutes() {
        assert_eq!(IDLE_RENEW_INTERVAL, Duration::from_mins(10));
        let entered = Instant::now();
        let deadline = next_idle_renew_deadline(entered);
        assert_eq!(deadline.duration_since(entered), Duration::from_mins(10));
    }

    #[tokio::test]
    async fn idle_stop_retires_a_task_whose_context_is_still_preparing() {
        tokio::task::LocalSet::new()
            .run_until(async {
                let account = Uuid::new_v4();
                let preparing = Arc::new(Notify::new());
                let reached = Arc::clone(&preparing);
                assert!(start_idle_task(
                    account,
                    async move |_| {
                        reached.notify_one();
                        std::future::pending().await
                    },
                    || true,
                    || false,
                ));
                tokio::time::timeout(Duration::from_secs(1), preparing.notified())
                    .await
                    .expect("任务开始准备连接上下文");
                stop_account(account);
                tokio::time::timeout(Duration::from_secs(1), async {
                    while idle_tasks()
                        .lock()
                        .expect("IDLE 槽位")
                        .contains_key(&account)
                    {
                        tokio::task::yield_now().await;
                    }
                })
                .await
                .expect("取消无须等待连接上下文准备完成");
            })
            .await;
    }
}
