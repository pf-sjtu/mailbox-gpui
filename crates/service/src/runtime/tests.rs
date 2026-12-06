use super::*;
use crate::sync_commands::FolderSyncReportDto;

#[test]
fn automatic_folder_fanout_is_bounded_and_inbox_has_priority() {
    let account = Uuid::new_v4();
    let inbox = Uuid::new_v4();
    let background = Uuid::new_v4();
    let current = Instant::now();
    let targets = [(Some(background), false), (Some(inbox), true)];
    let mut due = HashMap::new();
    assert_eq!(
        next_automatic_target(account, &targets, &due, false, current),
        Some((Some(inbox), true))
    );
    assert_eq!(
        next_automatic_target(account, &targets, &due, true, current),
        None
    );
    due.insert((account, Some(inbox)), current + Duration::from_mins(1));
    assert_eq!(
        next_automatic_target(account, &targets, &due, false, current),
        Some((Some(background), false))
    );
    assert_eq!(retry_delay("folder", 1), Duration::from_mins(10));
    assert!(retry_delay("inbox", 1) < Duration::from_mins(1));
}

#[test]
fn due_targets_batch_all_overdue_folders_with_inbox_first() {
    let account = Uuid::new_v4();
    let inbox = Uuid::new_v4();
    let archive = Uuid::new_v4();
    let sent = Uuid::new_v4();
    let current = Instant::now();
    let targets = [
        (Some(archive), false),
        (Some(sent), false),
        (Some(inbox), true),
    ];
    let mut due = HashMap::new();
    // sent 未到期 → 只有 inbox + archive 进入批
    due.insert((account, Some(sent)), current + Duration::from_mins(5));
    let batch = due_automatic_targets(account, &targets, &due, false, current);
    assert_eq!(
        batch,
        vec![(Some(inbox), true), (Some(archive), false)],
        "到期夹全部入批且 Inbox 第一"
    );
    assert!(due_automatic_targets(account, &targets, &due, true, current).is_empty());
}

#[test]
fn batch_due_writes_per_folder_results() {
    let account = Uuid::new_v4();
    let inbox = Uuid::new_v4();
    let archive = Uuid::new_v4();
    let missing = Uuid::new_v4();
    let mut failures = HashMap::new();
    let mut due = HashMap::new();
    let report = AccountSyncReportDto {
        account_id: account.to_string(),
        folders_synced: 1,
        total_inserted: 3,
        folders: vec![
            FolderSyncReportDto {
                folder_id: inbox.to_string(),
                name: "Inbox".into(),
                inserted: 3,
                skipped_existing: 0,
                uidvalidity_reset: false,
                imap_reconciliation: None,
                error: None,
            },
            FolderSyncReportDto {
                folder_id: archive.to_string(),
                name: "Archive".into(),
                inserted: 0,
                skipped_existing: 0,
                uidvalidity_reset: false,
                imap_reconciliation: None,
                error: Some("AUTHENTICATIONFAILED".into()),
            },
        ],
    };
    write_batch_due(
        &mut failures,
        &mut due,
        account,
        &[inbox, archive, missing],
        &Ok(report),
        &[inbox.to_string()],
    );
    let now = Instant::now();
    let poll = Duration::from_secs(poll_interval_secs());
    // 成功 Inbox：用户轮询间隔
    let inbox_due = *due.get(&(account, Some(inbox))).expect("inbox due");
    assert!(inbox_due > now && inbox_due <= now + poll + Duration::from_secs(5));
    // 认证失败夹：60min 长退避
    let archive_due = *due.get(&(account, Some(archive))).expect("archive due");
    assert!(archive_due > now + Duration::from_mins(59));
    // 预算截断导致的未出报告夹：不算失败，短间隔续跑（不进军 10min 退避）
    let missing_due = *due.get(&(account, Some(missing))).expect("missing due");
    assert!(
        missing_due <= now + DEFERRED_FOLDER_DELAY + Duration::from_secs(5),
        "未上报夹必须短间隔续跑"
    );
    assert!(
        !failures.contains_key(&(account, Some(missing))),
        "未上报夹不得计失败次数"
    );

    assert_deadline_backoff(account, inbox, archive);
}

fn assert_deadline_backoff(account: Uuid, inbox: Uuid, archive: Uuid) {
    // 整任务被预算截断：首次短间隔续跑，连续撞预算则进真退避（防 15s 热循环）
    let mut failures = HashMap::new();
    let mut due = HashMap::new();
    write_batch_due(
        &mut failures,
        &mut due,
        account,
        &[inbox, archive],
        &Err("SYNC_DEADLINE_EXCEEDED".into()),
        &[inbox.to_string()],
    );
    let now = Instant::now();
    for id in [inbox, archive] {
        let d = *due.get(&(account, Some(id))).expect("due written");
        assert!(
            d <= now + DEFERRED_FOLDER_DELAY + Duration::from_secs(5),
            "首次撞预算应短间隔续跑"
        );
        assert_eq!(failures.get(&(account, Some(id))), Some(&1));
    }
    due.clear();
    write_batch_due(
        &mut failures,
        &mut due,
        account,
        &[inbox, archive],
        &Err("SYNC_DEADLINE_EXCEEDED".into()),
        &[inbox.to_string()],
    );
    let now = Instant::now();
    for id in [inbox, archive] {
        let d = *due.get(&(account, Some(id))).expect("due written");
        if id == inbox {
            // Inbox 不能跟着普通夹吃 10min
            assert!(
                d > now + DEFERRED_FOLDER_DELAY && d <= now + Duration::from_mins(6),
                "Inbox 连续撞预算走指数退避，不得 10min"
            );
        } else {
            assert!(
                d > now + Duration::from_mins(9),
                "普通夹连续撞预算必须退避，不得 15s 热循环"
            );
        }
    }
    failures.clear();
    due.clear();

    // 整任务失败：所有请求夹统一退避
    let mut failures = HashMap::new();
    let mut due = HashMap::new();
    write_batch_due(
        &mut failures,
        &mut due,
        account,
        &[inbox, archive],
        &Err("connection timed out".into()),
        &[inbox.to_string()],
    );
    for id in [inbox, archive] {
        let d = *due.get(&(account, Some(id))).expect("due written");
        assert!(
            d > Instant::now() + Duration::from_mins(9),
            "folder backoff"
        );
    }
}

#[test]
fn sync_budget_scales_per_folder_and_caps() {
    let per_folder = crate::sync_commands::FOLDER_SYNC_TIMEOUT;
    assert_eq!(sync_budget_for(0), per_folder + SYNC_BUDGET_BASE);
    assert_eq!(sync_budget_for(1), per_folder + SYNC_BUDGET_BASE);
    assert_eq!(
        sync_budget_for(3),
        per_folder * 3 + SYNC_BUDGET_BASE,
        "多夹批任务预算必须随夹数增长"
    );
    assert!(
        sync_budget_for(2) > per_folder,
        "两夹预算必须大于单夹超时，否则批任务必被整任务截止线砍断"
    );
    assert_eq!(sync_budget_for(10_000), SYNC_BUDGET_MAX);
}

#[tokio::test]
async fn foreground_permits_ignore_saturated_background_pool() {
    let account = Uuid::new_v4();
    // 后台网络闸与同账户后台 lane 全部占满。
    let mut held = Vec::new();
    for _ in 0..NETWORK_BACKGROUND_PERMITS {
        held.push(
            acquire_network_background()
                .await
                .expect("background permit"),
        );
    }
    let lane = acquire_account(account).await.expect("background lane");
    let acquired =
        tokio::time::timeout(Duration::from_millis(200), acquire_foreground(account)).await;
    assert!(acquired.is_ok(), "前台开正文/发信不得等待后台收信让出许可");
    drop(acquired);
    drop(lane);
    drop(held);
}

#[test]
fn folder_due_is_never_shorter_than_inbox_due() {
    // 默认短轮询：文件夹维持 10min 下限
    assert_eq!(success_due_secs("folder", 60), 600);
    assert_eq!(success_due_secs("inbox", 60), 60);
    // 用户调大到 30min：文件夹跟随 30min，不得比 Inbox 勤
    assert_eq!(success_due_secs("folder", 1800), 1800);
    assert_eq!(success_due_secs("inbox", 1800), 1800);
    assert_eq!(success_due_secs("account", 1800), 1800);
}

#[test]
fn auth_failure_gets_long_backoff_while_transient_stays_exponential() {
    assert_eq!(failure_backoff(true, "inbox", 1), Duration::from_hours(1));
    assert_eq!(failure_backoff(true, "account", 3), Duration::from_hours(1));
    // 瞬时错误不受认证长退避影响
    assert_eq!(failure_backoff(false, "inbox", 1), Duration::from_secs(15));
    assert_eq!(failure_backoff(false, "folder", 1), Duration::from_mins(10));
}

#[test]
fn folder_failure_does_not_override_successful_inbox_in_account_result() {
    let inbox = Uuid::new_v4().to_string();
    let folder = |id: String, error: Option<String>| FolderSyncReportDto {
        folder_id: id,
        name: String::new(),
        inserted: 0,
        skipped_existing: 0,
        uidvalidity_reset: false,
        imap_reconciliation: None,
        error,
    };
    let result = Ok(AccountSyncReportDto {
        account_id: Uuid::new_v4().to_string(),
        folders_synced: 1,
        total_inserted: 0,
        folders: vec![
            folder(inbox.clone(), None),
            folder(
                Uuid::new_v4().to_string(),
                Some("IMAP_FOLDER_DENIED".into()),
            ),
        ],
    });
    assert_eq!(
        inbox_result_status(&result, &[inbox], "account"),
        Some("completed".into())
    );
    assert_eq!(
        inbox_result_status(&Err("RUNTIME_CANCELLED".into()), &[], "inbox"),
        None
    );
}

#[test]
fn automatic_jobs_stop_when_auto_sync_is_disabled_but_manual_jobs_remain_runnable() {
    assert!(!job_is_eligible(JobTrigger::Automatic, false));
    assert!(job_is_eligible(JobTrigger::Manual, false));
    assert!(job_is_eligible(JobTrigger::Automatic, true));
}

#[test]
fn aggregate_report_keeps_each_folder_result_across_continuations() {
    let account_id = Uuid::new_v4();
    let mut aggregate = AccountSyncReportDto {
        account_id: account_id.to_string(),
        folders_synced: 0,
        total_inserted: 0,
        folders: Vec::new(),
    };
    let first = AccountSyncReportDto {
        account_id: account_id.to_string(),
        folders_synced: 1,
        total_inserted: 2,
        folders: vec![FolderSyncReportDto {
            folder_id: Uuid::new_v4().to_string(),
            name: "Inbox".to_owned(),
            inserted: 2,
            skipped_existing: 0,
            uidvalidity_reset: false,
            imap_reconciliation: None,
            error: None,
        }],
    };
    let second = AccountSyncReportDto {
        account_id: account_id.to_string(),
        folders_synced: 0,
        total_inserted: 0,
        folders: vec![FolderSyncReportDto {
            folder_id: Uuid::new_v4().to_string(),
            name: "Archive".to_owned(),
            inserted: 0,
            skipped_existing: 0,
            uidvalidity_reset: false,
            imap_reconciliation: None,
            error: Some("timeout".to_owned()),
        }],
    };

    append_report(&mut aggregate, first);
    append_report(&mut aggregate, second);

    assert_eq!(aggregate.total_inserted, 2);
    assert_eq!(aggregate.folders_synced, 1);
    assert_eq!(aggregate.folders.len(), 2);
    assert_eq!(report_status(&aggregate), "partial");
}

#[test]
fn continuation_releases_the_account_for_a_later_folder_and_lowers_its_priority() {
    let account_id = Uuid::new_v4();
    let first_folder = Uuid::new_v4();
    let later_folder = Uuid::new_v4();
    let job = Job {
        request: AccountSyncRequestDto {
            account_id: account_id.to_string(),
            lookback_days: Some(30),
            history_backfill: false,
            folder_id: Some(first_folder.to_string()),
            folder_ids: None,
        },
        control: Arc::new(JobControl {
            id: Uuid::new_v4(),
            cancelled: AtomicBool::new(false),
            changed: Notify::new(),
        }),
        result: None,
        priority: 0,
        queued_at: Instant::now(),
        trigger: JobTrigger::Manual,
        remaining_folders: VecDeque::from([later_folder]),
        aggregate: None,
        split_attempted: true,
    };

    let continuation = continuation_after_folder(job).expect("later folder continues");

    assert_eq!(
        continuation.request.folder_id.as_deref(),
        Some(later_folder.to_string().as_str())
    );
    assert_eq!(continuation.priority, 2);
    assert!(continuation.remaining_folders.is_empty());
}
