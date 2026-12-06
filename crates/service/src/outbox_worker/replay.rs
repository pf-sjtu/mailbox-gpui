use super::*;
use crate::runtime::worker_telemetry::{self, Round, Wake, Worker};

/// 在 应用启动后拉起事件驱动的 outbox 与定时发送后台任务。
pub fn spawn_outbox_worker() {
    crate::platform::spawn(run_background_workers(
        outbox_worker_loop(),
        scheduled_worker_loop(),
    ));
}

pub(crate) async fn run_background_workers<O, S>(outbox: O, scheduled: S)
where
    O: std::future::Future<Output = ()>,
    S: std::future::Future<Output = ()>,
{
    tokio::join!(outbox, scheduled);
}

/// 根据最近到期 epoch 与当前时间计算休眠窗口，封顶于 fallback（默认 10min）。
pub(crate) fn compute_next_sleep(
    next_due_epoch: Option<i64>,
    now_epoch: i64,
    fallback: Duration,
) -> Duration {
    match next_due_epoch {
        Some(due) if due <= now_epoch => Duration::from_secs(5).min(fallback),
        Some(due) => {
            let delta = u64::try_from(due - now_epoch).unwrap_or(fallback.as_secs());
            Duration::from_secs(delta).min(fallback)
        }
        None => fallback,
    }
}

async fn next_outbox_sleep() -> Duration {
    if crate::app_lock_blocks_background_work() {
        return OUTBOX_FALLBACK_INTERVAL;
    }
    let Ok(db) = crate::database::service() else {
        return OUTBOX_FALLBACK_INTERVAL;
    };
    let now = current_outbox_epoch_secs();
    let horizon =
        now.saturating_add(i64::try_from(OUTBOX_FALLBACK_INTERVAL.as_secs()).unwrap_or(600));
    let next_due = db
        .read(move |store| {
            let has_due_at = |ts: i64| -> mailbox_core::AppResult<bool> {
                Ok(!store.list_due_outbox_operations(ts, 1)?.is_empty()
                    || !store
                        .list_due_outbox_reconciliation_operations(ts, 1)?
                        .is_empty())
            };
            if !has_due_at(horizon)? {
                return Ok(None);
            }
            if has_due_at(now)? {
                return Ok(Some(now));
            }
            let mut lo = now.saturating_add(1);
            let mut hi = horizon;
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                if has_due_at(mid)? {
                    hi = mid;
                } else {
                    lo = mid.saturating_add(1);
                }
            }
            Ok(Some(lo))
        })
        .await
        .ok()
        .flatten();
    compute_next_sleep(next_due, now, OUTBOX_FALLBACK_INTERVAL)
}

pub(crate) async fn outbox_worker_loop() {
    let mut cause = Wake::Startup;
    loop {
        worker_telemetry::wake(Worker::Outbox, cause);
        let outcome = match replay_outbox_round(false).await {
            Ok(()) => Round::Completed,
            Err(error) => {
                eprintln!("[background-send] round failed: {error}");
                Round::Failed
            }
        };
        worker_telemetry::finish(Worker::Outbox, outcome);
        let sleep_for = next_outbox_sleep().await;
        cause = tokio::select! {
            () = OUTBOX_WAKE.notified() => Wake::Signal,
            () = tokio::time::sleep(sleep_for) => Wake::Timer,
        };
    }
}

pub(crate) async fn replay_outbox_round(wait_for_gate: bool) -> Result<(), String> {
    let _gate = if wait_for_gate {
        OUTBOX_REPLAY_GATE.lock().await
    } else {
        match OUTBOX_REPLAY_GATE.try_lock() {
            Ok(guard) => guard,
            Err(_) => return Ok(()),
        }
    };
    if crate::app_lock_blocks_background_work() {
        return Ok(());
    }
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = Arc::new(Mutex::new(
        MailboxStore::open_app_database(&paths).map_err(|error| error.to_string())?,
    ));
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    let resolver = AppBackendResolver::new(Arc::clone(&store), config.clone());
    let executor = AppOutboxExecutor {
        message: BackendOutboxExecutor::new(resolver),
        store: Arc::clone(&store),
        config,
    };
    let executor = Arc::new(executor);
    let report =
        replay_pending_outbox_via_service(Arc::clone(&executor), OutboxReplayPolicy::default())
            .await
            .map_err(|error| error.to_string())?;
    reconcile_historical_outbox_operations(Arc::clone(&executor))
        .await
        .map_err(|error| error.to_string())?;
    if report.attempted > 0 {
        notify_outbox_change();
        eprintln!(
            "[outbox] replay attempted={} succeeded={} retried={}",
            report.attempted, report.succeeded, report.retried
        );
    }
    Ok(())
}

/// 每轮最多核对五条、每账户一条历史隔离操作；无法证明时只写冷却，不阻塞正常回放。
async fn reconcile_historical_outbox_operations(executor: Arc<AppOutboxExecutor>) -> AppResult<()> {
    let now = current_outbox_epoch_secs();
    let db = crate::database::service()?;
    let candidates = db
        .read(move |store| store.list_due_outbox_reconciliation_operations(now, 5))
        .await?;
    let mut accounts = HashSet::new();
    let mut tasks = tokio::task::JoinSet::new();
    for operation in candidates {
        if crate::app_lock_blocks_background_work() || !accounts.insert(operation.account_id) {
            continue;
        }
        let executor = Arc::clone(&executor);
        tasks.spawn(async move {
            let Ok(Some(_account)) = crate::runtime::try_acquire_account(operation.account_id)
            else {
                return Ok(());
            };
            let Ok(Ok(_network)) = tokio::time::timeout(
                Duration::from_millis(100),
                crate::runtime::acquire_network_background(),
            )
            .await
            else {
                return Ok(());
            };
            if crate::app_lock_blocks_background_work() {
                return Ok(());
            }
            let result = tokio::time::timeout(
                Duration::from_secs(30),
                executor.reconcile_remote_operation(&operation),
            )
            .await
            .unwrap_or_else(|_| mailbox_storage::OutboxReconciliationResult::Unknown {
                reason_code: "OUTBOX_RECONCILIATION_TIMEOUT".to_owned(),
            });
            let confirmed = matches!(
                result,
                mailbox_storage::OutboxReconciliationResult::KnownDone
                    | mailbox_storage::OutboxReconciliationResult::KnownEwsMove { .. }
            );
            let id = operation.id;
            db.write(move |store| store.apply_outbox_reconciliation_result(id, result, now))
                .await?;
            notify_outbox_change();
            if confirmed {
                notify_move_result(&operation, Some(true), None);
            }
            Ok(())
        });
    }
    let mut first_error = None;
    while let Some(result) = tasks.join_next().await {
        match result {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                first_error.get_or_insert(error);
            }
            Err(error) => {
                first_error.get_or_insert_with(|| AppError::Internal {
                    code: "OUTBOX_RECONCILIATION_INTERRUPTED".to_owned(),
                    message: error.to_string(),
                    retryable: false,
                });
            }
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// 生产 outbox 队列状态只经共享 `DbService` 读写；executor 的 store 仅用于协议解析，
/// 不承担 claim/finish 状态，避免与其他 app 命令抢独立连接。
pub(crate) async fn replay_pending_outbox_via_service<E>(
    executor: Arc<E>,
    policy: OutboxReplayPolicy,
) -> AppResult<OutboxReplayReport>
where
    E: OutboxReplayExecutor + 'static,
{
    let db = crate::database::service()?;
    let now = current_outbox_epoch_secs();
    let operations = db
        .write(move |store| {
            store.release_stale_outbox_running(15)?;
            store.list_due_outbox_operations(now, policy.batch_limit)
        })
        .await?;
    let mut operations = operations.into_iter();
    let mut tasks = tokio::task::JoinSet::new();
    let mut report = OutboxReplayReport {
        attempted: 0,
        succeeded: 0,
        retried: 0,
        failed: 0,
    };
    let mut first_error = None;
    loop {
        // 候选列表每个账户最多一项，共享后台网络预算。
        while tasks.len() < 4 && !crate::app_lock_blocks_background_work() {
            let Some(operation) = operations.next() else {
                break;
            };
            let executor = Arc::clone(&executor);
            tasks.spawn(async move { replay_one_due(executor.as_ref(), operation).await });
        }
        match tasks.join_next().await {
            Some(Ok(Ok(Some(outcome)))) => {
                report.attempted += 1;
                match outcome {
                    ReplayOutcome::Succeeded => report.succeeded += 1,
                    ReplayOutcome::Retried => report.retried += 1,
                    ReplayOutcome::Failed => report.failed += 1,
                }
            }
            Some(Ok(Ok(None))) => {}
            Some(Ok(Err(error))) => {
                first_error.get_or_insert(error);
            }
            Some(Err(error)) => {
                first_error.get_or_insert_with(|| AppError::Internal {
                    code: "OUTBOX_TASK_INTERRUPTED".to_owned(),
                    message: error.to_string(),
                    retryable: false,
                });
            }
            None => break,
        }
    }
    first_error.map_or(Ok(report), Err)
}

enum ReplayOutcome {
    Succeeded,
    Retried,
    Failed,
}

fn notify_outbox_change() {
    if let Some(supervisor) = crate::runtime::SUPERVISOR.get() {
        supervisor
            .app
            .emit(crate::platform::AppEvent::OutboxChanged);
    }
}

async fn replay_one_due(
    executor: &impl OutboxReplayExecutor,
    operation: OutboxOperation,
) -> AppResult<Option<ReplayOutcome>> {
    let Some(_account_permit) =
        crate::runtime::try_acquire_account(operation.account_id).map_err(|message| {
            AppError::Internal {
                code: "OUTBOX_ACCOUNT_GATE".to_owned(),
                message,
                retryable: true,
            }
        })?
    else {
        return Ok(None);
    };
    let Ok(network) = tokio::time::timeout(
        Duration::from_millis(100),
        crate::runtime::acquire_network_background(),
    )
    .await
    else {
        return Ok(None);
    };
    let _network_permit = network.map_err(|message| AppError::Internal {
        code: "OUTBOX_NETWORK_GATE".to_owned(),
        message,
        retryable: true,
    })?;
    if crate::app_lock_blocks_background_work() {
        return Ok(None);
    }
    let db = crate::database::service()?;
    let id = operation.id;
    let now = current_outbox_epoch_secs();
    if !db
        .write(move |store| store.claim_due_outbox_operation(id, "app-outbox-worker", now))
        .await?
    {
        return Ok(None);
    }
    if crate::app_lock_blocks_background_work() {
        db.write(move |store| store.release_outbox_operation_claim(id))
            .await?;
        return Ok(None);
    }
    let notify = |synced, rejection| notify_move_result(&operation, synced, rejection);
    let outcome;
    match tokio::time::timeout(
        Duration::from_secs(30),
        executor.replay_outbox_operation(&operation),
    )
    .await
    {
        Ok(Ok(())) => {
            db.write(move |store| store.mark_outbox_operation_succeeded(id))
                .await?;
            notify(Some(true), None);
            outcome = ReplayOutcome::Succeeded;
        }
        Ok(Err(error)) => {
            let uncertain = super::failure::write_outcome_unknown(&error);
            let rejection = (!uncertain).then(|| error.to_string());
            if db
                .write(move |store| record_outbox_failure(store, id, &error))
                .await?
            {
                outcome = ReplayOutcome::Retried;
            } else {
                outcome = ReplayOutcome::Failed;
                notify((!uncertain).then_some(false), rejection);
            }
        }
        Err(_) => {
            db.write(move |store| {
                store.require_outbox_operation_remote_verification(
                    id,
                    r#"{"code":"OUTBOX_OPERATION_TIMEOUT_OUTCOME_UNKNOWN"}"#,
                )
            })
            .await?;
            notify(None, None);
            outcome = ReplayOutcome::Failed;
        }
    }
    Ok(Some(outcome))
}

fn notify_move_result(
    operation: &OutboxOperation,
    synced: Option<bool>,
    rejection: Option<String>,
) {
    use crate::platform::AppEvent;
    let Some(supervisor) = crate::runtime::SUPERVISOR.get() else {
        return;
    };
    let Ok(payload) = serde_json::from_str::<serde_json::Value>(&operation.payload_json) else {
        return;
    };
    let event = match operation.kind {
        OutboxOperationKind::MoveFolder | OutboxOperationKind::RenameFolder
            if payload["reparent_rollback"].is_object() =>
        {
            AppEvent::FolderHierarchyChanged { synced }
        }
        OutboxOperationKind::Move if payload["move_source_folder_id"].is_string() => {
            AppEvent::MessageMoveResolved {
                operation_id: operation.id,
                confirmed: synced == Some(true),
                rejection,
            }
        }
        _ => return,
    };
    supervisor.app.emit(event);
}

pub(crate) fn current_outbox_epoch_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| i64::try_from(duration.as_secs()).ok())
        .unwrap_or(i64::MAX)
}

pub(crate) fn smtp_send_for_account_blocking(
    account_id: Uuid,
    draft: mailbox_backends::OutboundMessage,
    rfc822_id: String,
) -> Result<String, String> {
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        runtime.block_on(async {
            // 独立定时 worker 仍复用同账户 lane 与全局网络预算；此处不持 store mutex。
            let _account = super::scheduled::acquire_scheduled_account(account_id)?;
            let _network = crate::runtime::acquire_network_background().await?;
            if crate::app_lock_blocks_background_work() {
                return Err("APP_LOCKED".to_owned());
            }
            crate::message::smtp_send_for_account_with_id(account_id, draft, rfc822_id).await
        })
    })
    .join()
    .map_err(|_| "COMPOSE_OUTCOME_UNKNOWN: 定时发送任务中断".to_owned())?
}

/// 手动触发一轮 outbox 回放（供写操作后或调试使用）。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub async fn outbox_replay_now() -> Result<String, String> {
    crate::network_policy::require_network_access_str()?;
    replay_outbox_round(true).await?;
    wake_outbox_worker();
    Ok("ok".to_owned())
}
