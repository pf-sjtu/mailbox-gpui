use super::*;

tokio::task_local! { pub(crate) static CURRENT_JOB: Arc<JobControl>; }

pub(crate) fn start(app: AppHost, allow_automatic_ai: bool) {
    let (sender, mut receiver) = mpsc::channel::<Job>(QUEUE_CAPACITY);
    if SUPERVISOR
        .set(Supervisor {
            sender,
            runs: Mutex::new(VecDeque::new()),
            app,
        })
        .is_err()
    {
        return;
    }
    std::thread::Builder::new()
        .name("mailbox-runtime".into())
        .spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            let local = tokio::task::LocalSet::new();
            local.block_on(&runtime, async move {
                tokio::task::spawn_local(periodic_loop());
                tokio::task::spawn_local(notification_loop(allow_automatic_ai));
                let (finished, mut completions) = mpsc::channel::<JobCompletion>(4);
                let mut pending: Vec<Job> = Vec::new();
                let mut active = std::collections::HashSet::new();
                loop {
                    tokio::select! {
                        job = receiver.recv() => match job { Some(job) => pending.push(job), None => break },
                        completion = completions.recv() => if let Some(completion) = completion {
                            active.remove(&completion.account);
                            if let Some(continuation) = completion.continuation {
                                pending.push(continuation);
                            }
                        },
                    }
                    pending.sort_by_key(|job| job.priority);
                    while active.len() < 4 {
                        let Some(index) = pending.iter().position(|job| !active.contains(&job.request.account_id.parse::<Uuid>().expect("validated"))) else { break; };
                        let job = pending.remove(index);
                        let account = job.request.account_id.parse::<Uuid>().expect("validated");
                        active.insert(account);
                        let finished = finished.clone();
                        tokio::task::spawn_local(async move {
                            let continuation = run_job(job).await;
                            let _ = finished.send(JobCompletion { account, continuation }).await;
                        });
                    }
                }
            });
        })
        .expect("native sync runtime thread");
}

pub(crate) fn enqueue(
    request: AccountSyncRequestDto,
    result: Option<oneshot::Sender<Result<AccountSyncReportDto, String>>>,
    priority: u8,
    trigger: JobTrigger,
) -> Result<RunSnapshot, AppError> {
    Uuid::parse_str(&request.account_id)
        .map_err(|_| AppError::validation("INVALID_ACCOUNT_ID", "账户标识无效"))?;
    let service = SUPERVISOR
        .get()
        .ok_or_else(|| runtime_error("RUNTIME_NOT_READY"))?;
    let mut runs = service
        .runs
        .lock()
        .map_err(|_| runtime_error("RUNTIME_STATE_POISONED"))?;
    if trigger == JobTrigger::Automatic
        && let Some(run) = runs.iter().find(|r| {
            r.automatic
                && r.snapshot.account_id == request.account_id
                && r.snapshot.finished_at_epoch_secs.is_none()
        })
    {
        return Ok(run.snapshot.clone());
    }
    let key = format!(
        "{}:{:?}:{:?}:{}:{:?}",
        request.account_id,
        request.folder_id,
        request.folder_ids,
        request.history_backfill,
        request.lookback_days
    );
    // 长等待兼容调用不与无 receipt 的任务合并；账户 lane 仍保证无重叠执行。
    if result.is_none()
        && let Some(run) = runs
            .iter()
            .find(|r| r.key == key && r.snapshot.finished_at_epoch_secs.is_none())
    {
        return Ok(run.snapshot.clone());
    }
    if runs
        .iter()
        .filter(|r| r.snapshot.finished_at_epoch_secs.is_none())
        .count()
        >= QUEUE_CAPACITY
    {
        return Err(runtime_error("RUNTIME_QUEUE_FULL"));
    }
    while runs.len() >= RUN_HISTORY {
        let Some(index) = runs
            .iter()
            .position(|r| r.snapshot.finished_at_epoch_secs.is_some())
        else {
            break;
        };
        runs.remove(index);
    }
    let control = Arc::new(JobControl {
        id: Uuid::new_v4(),
        cancelled: AtomicBool::new(false),
        changed: Notify::new(),
    });
    let snapshot = RunSnapshot {
        run_id: control.id.to_string(),
        account_id: request.account_id.clone(),
        folder_id: request.folder_id.clone(),
        scope: if request.folder_id.is_none() {
            "account"
        } else {
            "folder"
        }
        .into(),
        inbox_status: None,
        status: "queued".into(),
        phase: "queued".into(),
        error: None,
        error_code: None,
        inserted: 0,
        queued_at_epoch_secs: now(),
        started_at_epoch_secs: 0,
        finished_at_epoch_secs: None,
        coverage: None,
    };
    service
        .sender
        .try_send(Job {
            request,
            control: Arc::clone(&control),
            result,
            priority,
            queued_at: Instant::now(),
            trigger,
            remaining_folders: VecDeque::new(),
            aggregate: None,
            split_attempted: false,
        })
        .map_err(|_| runtime_error("RUNTIME_QUEUE_FULL"))?;
    runs.push_back(RunEntry {
        snapshot: snapshot.clone(),
        key,
        control,
        automatic: trigger == JobTrigger::Automatic,
    });
    Ok(snapshot)
}

/// 向同步调度器提交请求。
///
/// # Errors
///
/// 同步请求无效、调度器不可用或任务执行失败时返回结构化业务错误。
pub fn runtime_sync_submit(request: AccountSyncRequestDto) -> Result<RunSnapshot, AppError> {
    crate::require_app_unlocked().map_err(|_| AppError::validation("APP_LOCKED", "应用已锁定"))?;
    enqueue(request, None, 0, JobTrigger::Manual)
}

pub(crate) async fn sync_compat(
    request: AccountSyncRequestDto,
) -> Result<AccountSyncReportDto, String> {
    let (send, receive) = oneshot::channel();
    enqueue(request, Some(send), 0, JobTrigger::Manual).map_err(|e| e.to_string())?;
    receive.await.map_err(|_| "RUNTIME_STOPPED".to_owned())?
}

/// 读取同步调度器及运行任务快照。
///
/// # Errors
///
/// 同步请求无效、调度器不可用或任务执行失败时返回结构化业务错误。
pub fn runtime_snapshot() -> Result<RuntimeSnapshot, AppError> {
    let service = SUPERVISOR
        .get()
        .ok_or_else(|| runtime_error("RUNTIME_NOT_READY"))?;
    let runs = service
        .runs
        .lock()
        .map_err(|_| runtime_error("RUNTIME_STATE_POISONED"))?;
    Ok(RuntimeSnapshot {
        runs: runs.iter().map(|r| r.snapshot.clone()).collect(),
        active_connections: NETWORK_BACKGROUND_PERMITS
            - NETWORK
                .get_or_init(|| Arc::new(Semaphore::new(NETWORK_BACKGROUND_PERMITS)))
                .available_permits(),
        background_connection_capacity: NETWORK_BACKGROUND_PERMITS,
        queue_depth: runs
            .iter()
            .filter(|r| r.snapshot.status == "queued")
            .count(),
        worker_activity: super::worker_telemetry::snapshot(),
    })
}

/// 取消指定的同步任务。
///
/// # Errors
///
/// 同步请求无效、调度器不可用或任务执行失败时返回结构化业务错误。
#[allow(clippy::needless_pass_by_value, reason = "保持既有请求参数签名")]
pub fn runtime_cancel(request: CancelRequest) -> Result<(), AppError> {
    let service = SUPERVISOR
        .get()
        .ok_or_else(|| runtime_error("RUNTIME_NOT_READY"))?;
    let runs = service
        .runs
        .lock()
        .map_err(|_| runtime_error("RUNTIME_STATE_POISONED"))?;
    if let Some(run) = runs.iter().find(|r| {
        r.snapshot.run_id == request.run_id && r.snapshot.finished_at_epoch_secs.is_none()
    }) {
        run.control.cancelled.store(true, Ordering::Release);
        run.control.changed.notify_one();
    }
    Ok(())
}

pub(crate) fn current_run_id() -> Option<String> {
    CURRENT_JOB.try_with(|j| j.id.to_string()).ok()
}

pub(crate) fn cancelled() -> bool {
    crate::app_lock_blocks_background_work()
        || CURRENT_JOB
            .try_with(|j| j.cancelled.load(Ordering::Acquire))
            .unwrap_or(false)
}

pub(crate) fn progress(phase: &str, inserted: Option<usize>) {
    let Some(id) = current_run_id() else {
        return;
    };
    if let Some(service) = SUPERVISOR.get()
        && let Ok(mut runs) = service.runs.lock()
        && let Some(run) = runs.iter_mut().find(|r| r.snapshot.run_id == id)
    {
        phase.clone_into(&mut run.snapshot.phase);
        if let Some(n) = inserted {
            run.snapshot.inserted = n;
        }
    }
}
