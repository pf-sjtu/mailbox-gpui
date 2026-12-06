use super::worker_telemetry::{self, Round, Wake, Worker};
use super::*;

/// 同步提交产生 pending notification intents 后戳醒派发循环；30s 兜底 tick 覆盖漏戳路径。
pub(crate) static NOTIFICATION_WAKE: Notify = Notify::const_new();
/// 到期调度变化、网络恢复或解锁时立即唤醒 `periodic_loop`，消除 5s 盲醒空转。
pub(crate) static PERIODIC_WAKE: Notify = Notify::const_new();

pub(crate) fn wake_periodic_loop() {
    PERIODIC_WAKE.notify_one();
}

/// 根据最近未被 IDLE 抑制的 due 与 60s 全扫兜底计算下次休眠窗口。
pub(crate) fn next_periodic_sleep(
    due: &HashMap<ScheduleKey, Instant>,
    last_full_scan: Option<Instant>,
    now: Instant,
    is_suppressed: impl Fn(Uuid, Option<Uuid>) -> bool,
) -> Duration {
    let full_due = last_full_scan.map_or(now, |t| t + Duration::from_mins(1));
    let earliest_due = due
        .iter()
        .filter(|((account, folder), _)| !is_suppressed(*account, *folder))
        .map(|(_, next)| *next)
        .min();
    let target = earliest_due.map_or(full_due, |d| d.min(full_due));
    target
        .saturating_duration_since(now)
        .clamp(Duration::from_secs(1), Duration::from_mins(1))
}

pub(crate) async fn notification_loop(allow_automatic_ai: bool) {
    let mut ai_next = Instant::now();
    loop {
        let cause = tokio::select! {
            () = NOTIFICATION_WAKE.notified() => Wake::Signal,
            () = tokio::time::sleep(Duration::from_secs(30)) => Wake::Timer,
        };
        worker_telemetry::wake(Worker::Notifications, cause);
        let Some(service) = SUPERVISOR.get() else {
            worker_telemetry::finish(Worker::Notifications, Round::Skipped);
            continue;
        };
        let app = service.app.clone();
        let result =
            tokio::task::spawn_blocking(move || crate::notifications::native::dispatch(&app)).await;
        worker_telemetry::finish(
            Worker::Notifications,
            match &result {
                Ok(Ok(Some(report))) => Round::Items(report.scanned),
                Ok(Ok(None)) => Round::Skipped,
                _ => Round::Failed,
            },
        );
        if allow_automatic_ai
            && matches!(result, Ok(Ok(Some(report))) if report.accepted > 0)
            && Instant::now() >= ai_next
        {
            ai_next = Instant::now() + Duration::from_mins(5);
            let local = chrono::Local::now();
            let now_epoch = local.timestamp();
            let _ = crate::ai::ai_inbox_summary_start(crate::AiInboxSummaryStartRequestDto {
                force: false,
                week_start_epoch: Some(crate::ai::default_week_start_epoch(now_epoch)),
                read_since_epoch: Some(now_epoch - 86_400),
                utc_offset_secs: Some(i64::from(local.offset().local_minus_utc())),
            });
        }
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "the periodic scheduler keeps due pruning, account filtering, inbox ordering, and enqueue receipts in one state transition"
)]
pub(crate) async fn periodic_loop() {
    // 惰性扫描：无到期任务时跳过配置读盘与 DB 扫描；按最近 due 或 60s 兜底全扫睡眠。
    let mut last_full_scan: Option<Instant> = None;
    let mut locked = false;
    let mut initial_wake = true;
    loop {
        let sleep_for = if locked {
            Duration::from_mins(1)
        } else {
            NEXT_DUE
                .get_or_init(|| Mutex::new(HashMap::new()))
                .lock()
                .map_or(Duration::from_secs(5), |due| {
                    next_periodic_sleep(
                        &due,
                        last_full_scan,
                        Instant::now(),
                        idle::idle_suppressed_due,
                    )
                })
        };
        let cause = tokio::select! {
            () = PERIODIC_WAKE.notified() => Wake::Signal,
            () = tokio::time::sleep(sleep_for) => if initial_wake { Wake::Startup } else { Wake::Timer },
        };
        initial_wake = false;
        worker_telemetry::wake(Worker::Scheduler, cause);
        locked = crate::app_lock_blocks_background_work();
        if locked {
            worker_telemetry::finish(Worker::Scheduler, Round::Skipped);
            continue;
        }
        {
            let scan_needed = NEXT_DUE
                .get_or_init(|| Mutex::new(HashMap::new()))
                .lock()
                .map_or(true, |due| {
                    due_scan_needed(&due, last_full_scan, Instant::now(), |account, folder| {
                        idle::idle_suppressed_due(account, folder)
                    })
                });
            if !scan_needed {
                worker_telemetry::finish(Worker::Scheduler, Round::Skipped);
                continue;
            }
        }
        last_full_scan = Some(Instant::now());
        let Ok(config) = AppConfig::load_default() else {
            worker_telemetry::finish(Worker::Scheduler, Round::Failed);
            continue;
        };
        if config.notifications.is_none() {
            worker_telemetry::finish(Worker::Scheduler, Round::Skipped);
            continue;
        }
        let Some(preference) = config.sync else {
            worker_telemetry::finish(Worker::Scheduler, Round::Skipped);
            continue;
        };
        if !preference.auto_sync_enabled {
            worker_telemetry::finish(Worker::Scheduler, Round::Skipped);
            continue;
        }
        let Ok(database) = crate::database::service() else {
            worker_telemetry::finish(Worker::Scheduler, Round::Failed);
            continue;
        };
        let Ok(accounts) = database
            .read(|store| {
                store
                    .list_accounts()?
                    .into_iter()
                    .map(|account| {
                        let folders = store.list_remote_folders(account.id)?;
                        Ok((account, folders))
                    })
                    .collect::<mailbox_core::AppResult<Vec<_>>>()
            })
            .await
        else {
            worker_telemetry::finish(Worker::Scheduler, Round::Failed);
            continue;
        };
        let busy: std::collections::HashSet<String> = SUPERVISOR
            .get()
            .and_then(|s| {
                s.runs.lock().ok().map(|runs| {
                    runs.iter()
                        .filter(|r| r.automatic && r.snapshot.finished_at_epoch_secs.is_none())
                        .map(|r| r.snapshot.account_id.clone())
                        .collect()
                })
            })
            .unwrap_or_default();
        let mut candidates = Vec::new();
        if let Ok(mut due) = NEXT_DUE.get_or_init(|| Mutex::new(HashMap::new())).lock() {
            due.retain(|(id, _), _| accounts.iter().any(|(a, _)| a.id == *id));
            for (account, folders) in accounts {
                if !matches!(
                    account.protocol,
                    ProtocolKind::ImapSmtp
                        | ProtocolKind::Exchange
                        | ProtocolKind::TempEmail
                        | ProtocolKind::Pop3Smtp
                        | ProtocolKind::Jmap
                ) {
                    continue;
                }
                let targets = if matches!(
                    account.protocol,
                    ProtocolKind::TempEmail | ProtocolKind::Pop3Smtp | ProtocolKind::Jmap
                ) || folders.is_empty()
                {
                    vec![(None, true)]
                } else {
                    folders
                        .iter()
                        .filter(|f| !crate::sync_commands::should_skip_routine_folder_sync(f))
                        .filter(|f| !preference.sync_subscribed_only || f.subscribed)
                        .map(|f| (Some(f.id), f.special_use == Some(SpecialUse::Inbox)))
                        .collect()
                };
                let mut due_targets = due_automatic_targets(
                    account.id,
                    &targets,
                    &due,
                    busy.contains(&account.id.to_string()),
                    Instant::now(),
                );
                // Inbox IDLE 长连接存活期间抑制该夹的轮询目标（推送替代轮询）。
                if idle_alive(account.id) {
                    due_targets.retain(|(_, inbox)| !*inbox);
                }
                // IMAP / Exchange：同账户到期文件夹合并为一个批任务（复用单条会话/FindFolder）；
                // TempEmail 仍走单目标。
                if matches!(
                    account.protocol,
                    ProtocolKind::ImapSmtp | ProtocolKind::Exchange
                ) && due_targets.len() > 1
                {
                    let has_inbox = due_targets.iter().any(|(_, inbox)| *inbox);
                    candidates.push((account.id, due_targets, has_inbox));
                } else if let Some((folder, inbox)) = due_targets.first().copied() {
                    candidates.push((account.id, vec![(folder, inbox)], inbox));
                }
            }
        }
        candidates.sort_by_key(|(_, _, inbox)| !*inbox);
        // 调度口径为本轮处理的到期账户；任务实际提交或合并由队列快照区分。
        worker_telemetry::finish(Worker::Scheduler, Round::Items(candidates.len()));
        for (account, due_targets, inbox) in candidates {
            let folder_ids: Vec<String> = due_targets
                .iter()
                .filter_map(|(folder, _)| folder.map(|f| f.to_string()))
                .collect();
            // 下次 due 在任务终态时设置；合并中的任务不得把 due 不断往后推。
            let _ = enqueue(
                AccountSyncRequestDto {
                    account_id: account.to_string(),
                    lookback_days: Some(preference.default_lookback_days),
                    history_backfill: false,
                    folder_id: if folder_ids.len() == 1 {
                        folder_ids.first().cloned()
                    } else {
                        None
                    },
                    folder_ids: (folder_ids.len() > 1).then_some(folder_ids),
                },
                None,
                if inbox { 0 } else { 2 },
                JobTrigger::Automatic,
            );
        }
    }
}

/// 惰性扫描判定：60s 兜底全扫，或存在未被 IDLE 抑制的到期 due。
/// `due.is_empty()` 不再单独触发扫描——空闲调度器不读配置/DB；
/// 被 Inbox IDLE 推送覆盖的 due 不算「需要扫描」，但保留在表中供退出后恢复。
pub(crate) fn due_scan_needed(
    due: &HashMap<ScheduleKey, Instant>,
    last_full_scan: Option<Instant>,
    now: Instant,
    is_suppressed: impl Fn(Uuid, Option<Uuid>) -> bool,
) -> bool {
    last_full_scan.is_none_or(|t| now.duration_since(t) >= Duration::from_mins(1))
        || due
            .iter()
            .any(|((account, folder), next)| *next <= now && !is_suppressed(*account, *folder))
}

/// 同账户全部到期目标（Inbox 排序在前）；账户忙时为空。
pub(crate) fn due_automatic_targets(
    account: Uuid,
    targets: &[(Option<Uuid>, bool)],
    due: &HashMap<ScheduleKey, Instant>,
    busy: bool,
    current: Instant,
) -> Vec<(Option<Uuid>, bool)> {
    if busy {
        return Vec::new();
    }
    let mut due_targets: Vec<_> = targets
        .iter()
        .copied()
        .filter(|(folder, _)| {
            due.get(&(account, *folder))
                .is_none_or(|next| *next <= current)
        })
        .collect();
    due_targets.sort_by_key(|(folder, inbox)| {
        (
            !*inbox,
            due.get(&(account, *folder)).copied().unwrap_or(current),
        )
    });
    due_targets
}

#[cfg(test)]
pub(crate) fn next_automatic_target(
    account: Uuid,
    targets: &[(Option<Uuid>, bool)],
    due: &HashMap<ScheduleKey, Instant>,
    busy: bool,
    current: Instant,
) -> Option<(Option<Uuid>, bool)> {
    if busy {
        return None;
    }
    targets
        .iter()
        .copied()
        .filter(|(folder, _)| {
            due.get(&(account, *folder))
                .is_none_or(|next| *next <= current)
        })
        .min_by_key(|(folder, inbox)| {
            (
                !*inbox,
                due.get(&(account, *folder)).copied().unwrap_or(current),
            )
        })
}
