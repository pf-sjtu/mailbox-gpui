use super::*;

pub(crate) fn job_is_eligible(trigger: JobTrigger, auto_sync_enabled: bool) -> bool {
    trigger == JobTrigger::Manual || auto_sync_enabled
}

pub(crate) fn append_report(aggregate: &mut AccountSyncReportDto, report: AccountSyncReportDto) {
    aggregate.folders_synced = aggregate
        .folders_synced
        .saturating_add(report.folders_synced);
    aggregate.total_inserted = aggregate
        .total_inserted
        .saturating_add(report.total_inserted);
    aggregate.folders.extend(report.folders);
}

pub(crate) fn automatic_job_still_enabled(trigger: JobTrigger) -> bool {
    if trigger == JobTrigger::Manual {
        return true;
    }
    let Ok(paths) = AppPaths::default_paths() else {
        return false;
    };
    let Ok(config) = AppConfig::load_from_paths(&paths) else {
        return false;
    };
    job_is_eligible(
        trigger,
        config
            .sync
            .is_some_and(|preference| preference.auto_sync_enabled),
    )
}

pub(crate) async fn prepare_manual_full_job(job: &mut Job) -> Result<(), String> {
    if job.trigger != JobTrigger::Manual
        || job.request.folder_id.is_some()
        || job.request.folder_ids.is_some()
        || job.split_attempted
    {
        return Ok(());
    }
    job.split_attempted = true;
    let account =
        Uuid::parse_str(&job.request.account_id).map_err(|_| "INVALID_ACCOUNT_ID".to_owned())?;
    let database = crate::database::service().map_err(|error| error.to_string())?;
    let is_folder_protocol = database
        .read(move |store| {
            Ok(store.account_by_id(account)?.is_some_and(|account| {
                matches!(
                    account.protocol,
                    ProtocolKind::ImapSmtp | ProtocolKind::Exchange
                )
            }))
        })
        .await
        .map_err(|error| error.to_string())?;
    if !is_folder_protocol {
        return Ok(());
    }
    let folders = manual_sync_folder_ids(account).await?;
    let Some(first) = folders.first() else {
        // 本地尚无目录时保留原 full-sync，以便 provider discovery 先落库。
        return Ok(());
    };
    job.request.folder_id = Some(first.to_string());
    job.remaining_folders = folders.into_iter().skip(1).collect();
    job.aggregate = Some(AccountSyncReportDto {
        account_id: job.request.account_id.clone(),
        folders_synced: 0,
        total_inserted: 0,
        folders: Vec::new(),
    });
    Ok(())
}

async fn manual_sync_folder_ids(account: Uuid) -> Result<Vec<Uuid>, String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let preference = AppConfig::load_from_paths(&paths)
        .map_err(|error| error.to_string())?
        .sync
        .unwrap_or_default();
    let database = crate::database::service().map_err(|error| error.to_string())?;
    let mut folders = database
        .read(move |store| store.list_remote_folders(account))
        .await
        .map_err(|error| error.to_string())?;
    folders.retain(|folder| !crate::sync_commands::should_skip_routine_folder_sync(folder));
    if preference.sync_subscribed_only {
        folders.retain(|folder| folder.subscribed);
    }
    folders.sort_by_key(|folder| folder.special_use != Some(SpecialUse::Inbox));
    Ok(folders.into_iter().map(|folder| folder.id).collect())
}

pub(crate) fn continuation_after_folder(mut job: Job) -> Option<Job> {
    let next = job.remaining_folders.pop_front()?;
    job.request.folder_id = Some(next.to_string());
    // 连续任务让出账号 active 槽，并低于到期 Inbox，避免全账户同步饿死实时收信。
    job.priority = job.priority.max(2);
    job.queued_at = Instant::now();
    Some(job)
}

pub(crate) fn update_queued_aggregate(control: &JobControl, report: &AccountSyncReportDto) {
    if let Some(service) = SUPERVISOR.get()
        && let Ok(mut runs) = service.runs.lock()
        && let Some(run) = runs.iter_mut().find(|run| run.control.id == control.id)
    {
        run.snapshot.status = "queued".into();
        run.snapshot.phase = "queued".into();
        run.snapshot.inserted = report.total_inserted;
    }
}

/// 本次任务的预算：批任务按显式夹数，单夹任务按 1，账户级用上限做宽松兜底。
///
/// 账户级任务无法在 discovery 前知道真实夹数（新账户本地 0 个、LIST 也可能新增），
/// 外层只能当卡死兜底；真正上限由 `sync_account_inner` / `sync_exchange_account`
/// 按发现后的夹数计算的预算控制。
fn job_sync_budget(request: &AccountSyncRequestDto) -> Duration {
    if let Some(ids) = &request.folder_ids {
        sync_budget_for(ids.len())
    } else if request.folder_id.is_some() {
        sync_budget_for(1)
    } else {
        SYNC_BUDGET_MAX
    }
}

#[test]
fn runtime_budget_uses_the_request_scope_until_discovery() {
    let mut request = AccountSyncRequestDto {
        account_id: Uuid::new_v4().to_string(),
        lookback_days: Some(30),
        history_backfill: false,
        folder_id: None,
        folder_ids: None,
    };
    assert_eq!(job_sync_budget(&request), SYNC_BUDGET_MAX);
    request.folder_id = Some(Uuid::new_v4().to_string());
    assert_eq!(job_sync_budget(&request), sync_budget_for(1));
    request.folder_id = None;
    request.folder_ids = Some((0..3).map(|_| Uuid::new_v4().to_string()).collect());
    assert_eq!(job_sync_budget(&request), sync_budget_for(3));
    assert!(job_sync_budget(&request) > sync_budget_for(1));
}

#[allow(
    clippy::too_many_lines,
    reason = "the terminal state machine must keep continuation, cancellation, receipt, backoff, and account status transitions together"
)]
pub(crate) async fn run_job(mut job: Job) -> Option<Job> {
    let id = job.control.id;
    mailbox_core::record_operation("sync.runtime.queue", job.queued_at.elapsed(), true);
    let account = Uuid::parse_str(&job.request.account_id).expect("validated account id");
    let mut result: Result<AccountSyncReportDto, String> = CURRENT_JOB
        .scope(Arc::clone(&job.control), async {
            if !automatic_job_still_enabled(job.trigger) {
                return Err("RUNTIME_AUTOMATIC_SYNC_DISABLED".into());
            }
            if cancelled() {
                return Err("RUNTIME_CANCELLED".into());
            }
            let force_discovery = job.trigger == JobTrigger::Manual
                && job.request.folder_id.is_none()
                && job.request.folder_ids.is_none()
                && !job.split_attempted;
            prepare_manual_full_job(&mut job).await?;
            let work = async {
                let account_wait = mailbox_core::Timer::start();
                let account_permit = acquire_account(account).await;
                account_wait.record("sync.runtime.account_wait", account_permit.is_ok());
                let _account = account_permit?;
                let network_wait = mailbox_core::Timer::start();
                let network_permit = acquire_network_background().await;
                network_wait.record("sync.runtime.network_wait", network_permit.is_ok());
                let _network = network_permit?;
                if cancelled() {
                    return Err("RUNTIME_CANCELLED".into());
                }
                let requested_folder = job
                    .request
                    .folder_id
                    .as_deref()
                    .and_then(|f| f.parse::<Uuid>().ok());
                let scope =
                    if let (false, Some(folder_id)) = (job.aggregate.is_some(), requested_folder) {
                        let folder = crate::database::service()
                            .map_err(|e| e.to_string())?
                            .read(move |s| s.folder_by_id(folder_id))
                            .await
                            .map_err(|e| e.to_string())?;
                        if folder.special_use == Some(SpecialUse::Inbox) {
                            "inbox"
                        } else {
                            "folder"
                        }
                    } else {
                        "account"
                    };
                if let Some(service) = SUPERVISOR.get()
                    && let Ok(mut runs) = service.runs.lock()
                    && let Some(run) = runs.iter_mut().find(|r| r.control.id == id)
                {
                    run.snapshot.status = "running".into();
                    run.snapshot.phase = "connecting".into();
                    scope.clone_into(&mut run.snapshot.scope);
                    if run.snapshot.started_at_epoch_secs == 0 {
                        run.snapshot.started_at_epoch_secs = now();
                    }
                }
                let app = SUPERVISOR.get().map(|s| s.app.clone());
                let folder = job
                    .request
                    .folder_id
                    .as_deref()
                    .map(Uuid::parse_str)
                    .transpose()
                    .map_err(|_| "INVALID_FOLDER_ID".to_owned())?;
                let folder_ids = job
                    .request
                    .folder_ids
                    .as_ref()
                    .map(|ids| {
                        ids.iter()
                            .map(|id| id.parse::<Uuid>())
                            .collect::<Result<Vec<_>, _>>()
                    })
                    .transpose()
                    .map_err(|_| "INVALID_FOLDER_ID".to_owned())?;
                // 预算按夹数缩放；外层再留一份 base 做登录/发现卡死的兜底。
                let budget = job_sync_budget(&job.request);
                let provider_work = mailbox_core::Timer::start();
                let result = tokio::time::timeout(
                    budget.saturating_add(SYNC_BUDGET_BASE),
                    crate::sync_commands::sync_account_inner(
                        app,
                        account,
                        job.request.lookback_days,
                        job.request.history_backfill,
                        folder,
                        folder_ids,
                        force_discovery,
                    ),
                )
                .await;
                provider_work.record(
                    "sync.runtime.provider_work",
                    result.as_ref().is_ok_and(Result::is_ok),
                );
                let report = result.map_err(|_| "SYNC_DEADLINE_EXCEEDED".to_owned())??;
                if force_discovery
                    && job.aggregate.is_some()
                    && let Ok(updated) = manual_sync_folder_ids(account).await
                {
                    // 以 LIST 后的目标重新安排续跑，保留本轮已尝试的首夹。
                    job.remaining_folders = updated
                        .into_iter()
                        .filter(|id| Some(*id) != folder)
                        .collect();
                }
                Ok(report)
            };
            tokio::select! {
                result = work => result,
                () = job.control.changed.notified() => Err("RUNTIME_CANCELLED".into()),
            }
        })
        .await;
    if let Ok(report) = result {
        if let Some(aggregate) = job.aggregate.as_mut() {
            append_report(aggregate, report);
            update_queued_aggregate(&job.control, aggregate);
            if !job.control.cancelled.load(Ordering::Acquire) && !job.remaining_folders.is_empty() {
                return continuation_after_folder(job);
            }
            result = Ok(job
                .aggregate
                .take()
                .expect("aggregate exists while completing full run"));
        } else {
            result = Ok(report);
        }
    }
    let mut run_scope = SUPERVISOR
        .get()
        .and_then(|s| s.runs.lock().ok())
        .and_then(|runs| {
            runs.iter()
                .find(|r| r.control.id == id)
                .map(|r| r.snapshot.scope.clone())
        })
        .unwrap_or_else(|| "account".into());
    if let Err(error) = &result
        && run_scope != "inbox"
        && sync_error_scope(error) == "folder"
    {
        run_scope = "folder".into();
    }
    let folders = if let Ok(database) = crate::database::service() {
        database.read(move |s| s.list_folders(account)).await.ok()
    } else {
        None
    };
    let inbox_ids = folders
        .iter()
        .flatten()
        .filter(|f| f.special_use == Some(SpecialUse::Inbox))
        .map(|f| f.id.to_string())
        .collect::<Vec<_>>();
    let inbox_status = inbox_result_status(&result, &inbox_ids, &run_scope);
    // 账户状态先提交，再发完成事件，保证 UI 刷新不会读到更新前的 needs_auth。
    let new_status = match &result {
        Ok(report) if report.folders.iter().any(|f| f.error.is_none()) => {
            Some(mailbox_core::AccountStatus::Active)
        }
        Err(error) if authentication_rejected(error) && run_scope != "folder" => {
            Some(mailbox_core::AccountStatus::NeedsAuth)
        }
        _ => None,
    };
    if let Some(status) = new_status
        && let Ok(database) = crate::database::service()
    {
        let status_commit = mailbox_core::Timer::start();
        let write_result = database
            .write(move |s| s.update_account_status(account, status))
            .await;
        status_commit.record("sync.runtime.status_commit", write_result.is_ok());
    }
    if let Some(service) = SUPERVISOR.get() {
        let snapshot = if let Ok(mut runs) = service.runs.lock() {
            let success = runs
                .iter()
                .filter(|run| run.snapshot.account_id == job.request.account_id)
                .filter_map(|run| run.snapshot.coverage.as_ref()?.last_success_at_epoch_secs)
                .max();
            let requested = job
                .request
                .folder_ids
                .iter()
                .flatten()
                .map(String::as_str)
                .chain(job.request.folder_id.as_deref())
                .collect::<Vec<_>>();
            let scope = folders
                .iter()
                .flatten()
                .filter_map(|folder| {
                    let id = folder.id.to_string();
                    (requested.contains(&id.as_str()) || job.remaining_folders.contains(&folder.id))
                        .then(|| (id, folder.path.clone()))
                })
                .collect::<Vec<_>>();
            runs.iter_mut().find(|r| r.control.id == id).map(|run| {
                run.snapshot.finished_at_epoch_secs = Some(now());
                run.snapshot.scope.clone_from(&run_scope);
                run.snapshot.inbox_status.clone_from(&inbox_status);
                match &result {
                    Ok(report) => {
                        run.snapshot.status = report_status(report).into();
                        run.snapshot.inserted = report.total_inserted;
                        if run.snapshot.status != "completed" {
                            run.snapshot.error =
                                Some("部分文件夹同步未完成，将按退避计划重试".into());
                            run.snapshot.error_code = report
                                .folders
                                .iter()
                                .find_map(|f| f.error.as_deref())
                                .map(stable_error_code);
                        }
                    }
                    Err(error) => {
                        let cancelled = job.control.cancelled.load(Ordering::Acquire)
                            || error.contains("APP_LOCKED")
                            || error == "RUNTIME_CANCELLED"
                            || error == "RUNTIME_AUTOMATIC_SYNC_DISABLED";
                        run.snapshot.status = if cancelled { "cancelled" } else { "failed" }.into();
                        let auth = authentication_rejected(error);
                        run.snapshot.error_code = Some(if cancelled {
                            "RUNTIME_CANCELLED".into()
                        } else if auth {
                            "AUTH_REQUIRED".into()
                        } else {
                            stable_error_code(error)
                        });
                        run.snapshot.error = Some(
                            if cancelled {
                                "任务已取消"
                            } else if auth {
                                "账户认证失败，请检查凭据"
                            } else {
                                "同步暂时失败，后台会重试；可查看诊断记录"
                            }
                            .into(),
                        );
                    }
                }
                if run.snapshot.status != "cancelled" {
                    let mut coverage = SyncCoverage::from_round(
                        &result,
                        job.aggregate.as_ref(),
                        &scope,
                        run.snapshot.finished_at_epoch_secs.unwrap_or_default(),
                        folders.is_some(),
                    );
                    coverage.last_success_at_epoch_secs =
                        coverage.last_success_at_epoch_secs.max(success);
                    run.snapshot.coverage = Some(coverage);
                }
                run.snapshot.status.clone_into(&mut run.snapshot.phase);
                run.snapshot.clone()
            })
        } else {
            None
        };
        if let Some(snapshot) = snapshot {
            // 新邮件落库即唤醒通知派发，不等 30s 兜底 tick。
            if let Ok(report) = &result
                && report.total_inserted > 0
            {
                // 通知唤醒前先完成 L0 分类与账户原生规则执行，确保被规则移走/标读的邮件不弹横幅。
                crate::rules::run_pre_notify_triage_and_rules(account).await;
                NOTIFICATION_WAKE.notify_one();
                // 新邮件落库同时戳醒 AI 分级流水线（内部按开关/锁门自行短路）。
                crate::ai::triage::TRIAGE_WAKE.notify_one();
                // Jev 先验评分：只有信封也要评（正文到手后再覆盖）。
                crate::ai::jev::JEV_WAKE.notify_one();
            }
            service
                .app
                .emit(crate::platform::AppEvent::SyncCompleted(snapshot.clone()));
            record_diagnostic(&snapshot);
        }
    }
    let key = (
        account,
        job.request
            .folder_id
            .as_deref()
            .and_then(|f| f.parse().ok()),
    );
    let batch_ids: Vec<Uuid> = job
        .request
        .folder_ids
        .as_ref()
        .map(|ids| {
            ids.iter()
                .filter_map(|id| id.parse::<Uuid>().ok())
                .collect()
        })
        .unwrap_or_default();
    let automatically_disabled = result
        .as_ref()
        .err()
        .is_some_and(|error| error == "RUNTIME_AUTOMATIC_SYNC_DISABLED");
    let failed = result
        .as_ref()
        .map_or(true, |report| report_status(report) != "completed");
    // 认证失败按 K-9/Thunderbird 实践长退避 60min：坏凭据下不再每分钟撞登录墙。
    // 与上方 NeedsAuth 迁移同条件（folder scope 不参与）。
    let auth_failed = result
        .as_ref()
        .err()
        .is_some_and(|error| authentication_rejected(error))
        && run_scope != "folder";
    if let Ok(mut failures) = FAILURES.get_or_init(|| Mutex::new(HashMap::new())).lock()
        && let Ok(mut due) = NEXT_DUE.get_or_init(|| Mutex::new(HashMap::new())).lock()
    {
        if !batch_ids.is_empty() {
            // 批任务：逐夹按各自成败回写 due（共享会话不影响调度粒度）。
            write_batch_due(
                &mut failures,
                &mut due,
                account,
                &batch_ids,
                &result,
                &inbox_ids,
            );
        } else if failed
            && !job.control.cancelled.load(Ordering::Acquire)
            && !automatically_disabled
        {
            let attempt = failures.entry(key).or_default();
            *attempt = attempt.saturating_add(1);
            let delay = failure_backoff(auth_failed, &run_scope, *attempt);
            due.insert(key, Instant::now() + delay);
        } else {
            failures.remove(&key);
            let poll_secs = poll_interval_secs();
            let seconds = success_due_secs(&run_scope, poll_secs);
            due.insert(key, Instant::now() + Duration::from_secs(seconds));
        }
    }
    // ImapSmtp 账户同步成功后尝试挂 Inbox IDLE（幂等；非 IMAP/锁定/关闭自动同步时跳过）。
    if let Ok(report) = &result
        && report.folders.iter().any(|f| f.error.is_none())
    {
        maybe_start(account);
    }
    if let Some(send) = job.result {
        let _ = send.send(result);
    }
    None
}
