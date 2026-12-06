use super::*;

#[tokio::test]
async fn idle_registry_tracks_liveness_and_stop_account_cancels() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let account = Uuid::new_v4();
            let cancel = Arc::new(AtomicBool::new(false));
            let flag = Arc::clone(&cancel);
            let task = tokio::task::spawn_local(async move {
                while !flag.load(Ordering::Acquire) {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            });
            idle::idle_tasks().lock().expect("idle tasks").insert(
                account,
                idle::IdleHandle {
                    cancel,
                    wake: Arc::new(Notify::new()),
                    task,
                },
            );
            assert!(idle::idle_alive(account));
            idle::stop_account(account);
            assert!(
                !idle::idle_alive(account),
                "stopped account must not suppress polling"
            );
            // 任务收到 cancel 后自行退出
            tokio::time::sleep(Duration::from_millis(30)).await;
        })
        .await;
}

#[tokio::test]
async fn account_lane_is_shared_and_released_after_cancel() {
    let account = Uuid::new_v4();
    let first = acquire_account(account).await.expect("first permit");
    let second = tokio::time::timeout(Duration::from_millis(20), acquire_account(account)).await;
    assert!(
        second.is_err(),
        "same account may not open a second remote operation"
    );
    drop(first);
    assert!(
        tokio::time::timeout(Duration::from_millis(100), acquire_account(account))
            .await
            .is_ok()
    );
}

#[test]
fn transient_errors_never_demand_new_credentials() {
    for error in [
        "connection timed out",
        "network error IMAP_CONNECT_FAILED",
        "EWS_GET_ITEM_FAILED",
        "authenticated but not connected",
    ] {
        assert!(!authentication_rejected(error), "{error}");
    }
    for error in [
        "IMAP_CREDENTIAL_MISSING",
        "AUTHENTICATIONFAILED",
        "EWS_AUTH_FAILED",
        "invalid_grant",
    ] {
        assert!(authentication_rejected(error), "{error}");
    }
}

#[test]
fn failed_or_partial_folders_are_not_success() {
    let mut report = crate::sync_commands::AccountSyncReportDto {
        account_id: Uuid::nil().to_string(),
        folders_synced: 0,
        total_inserted: 0,
        folders: vec![crate::sync_commands::FolderSyncReportDto {
            folder_id: String::new(),
            name: String::new(),
            inserted: 0,
            skipped_existing: 0,
            uidvalidity_reset: false,
            imap_reconciliation: None,
            error: Some("timeout".into()),
        }],
    };
    assert_eq!(report_status(&report), "failed");
    report
        .folders
        .push(crate::sync_commands::FolderSyncReportDto {
            folder_id: String::new(),
            name: String::new(),
            inserted: 1,
            skipped_existing: 0,
            uidvalidity_reset: false,
            imap_reconciliation: None,
            error: None,
        });
    assert_eq!(report_status(&report), "partial");
}

#[tokio::test]
async fn idle_stop_account_wakes_wait_immediately() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let account = Uuid::new_v4();
            let cancel = Arc::new(AtomicBool::new(false));
            let wake = Arc::new(Notify::new());
            let flag = Arc::clone(&cancel);
            let signal = Arc::clone(&wake);
            // 模拟在退避/等待中休眠的任务：只有 wake 戳醒或超长超时才会退出。
            let task = tokio::task::spawn_local(async move {
                tokio::select! {
                    () = tokio::time::sleep(Duration::from_mins(10)) => {}
                    () = signal.notified() => {}
                }
                assert!(
                    flag.load(Ordering::Acquire),
                    "wake 到达时 cancel 必须已置位"
                );
            });
            idle::idle_tasks()
                .lock()
                .expect("idle tasks")
                .insert(account, idle::IdleHandle { cancel, wake, task });
            idle::stop_account(account);
            let handle = idle::idle_tasks()
                .lock()
                .expect("idle tasks")
                .remove(&account)
                .expect("退出前保留原任务句柄");
            tokio::time::timeout(Duration::from_secs(1), handle.task)
                .await
                .expect("取消立即唤醒任务")
                .expect("旧任务正常退出");
        })
        .await;
    // 任务本体由 select 即时退出；此处仅验证注册表语义，真实 IMAP 等待由 idle_wait_once 的
    // should_stop 看门狗与 wake select 双通道覆盖。
}

#[tokio::test]
async fn stopped_idle_retains_slot_until_its_task_releases_the_connection() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let account = Uuid::new_v4();
            let (finish, retire) = oneshot::channel::<()>();
            let task = tokio::task::spawn_local(async move {
                retire.await.expect("允许旧连接完成退出");
            });
            idle::idle_tasks().lock().expect("idle tasks").insert(
                account,
                idle::IdleHandle {
                    cancel: Arc::new(AtomicBool::new(false)),
                    wake: Arc::new(Notify::new()),
                    task,
                },
            );

            idle::stop_account(account);

            assert!(!idle::idle_alive(account), "取消立即恢复 Inbox 轮询");
            let handle = idle::idle_tasks()
                .lock()
                .expect("idle tasks")
                .remove(&account)
                .expect("旧连接退出之前须继续保留同账号的 IDLE 槽位");
            assert!(!handle.task.is_finished());
            finish.send(()).expect("允许旧任务退出");
            handle.task.await.expect("旧任务正常退出");
        })
        .await;
}

#[tokio::test]
async fn idle_suppressed_due_tracks_inbox_mapping() {
    tokio::task::LocalSet::new()
        .run_until(async {
            let account = Uuid::new_v4();
            let inbox = Uuid::new_v4();
            let other = Uuid::new_v4();
            let cancel = Arc::new(AtomicBool::new(false));
            let flag = Arc::clone(&cancel);
            let task = tokio::task::spawn_local(async move {
                while !flag.load(Ordering::Acquire) {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            });
            idle::idle_tasks().lock().expect("idle tasks").insert(
                account,
                idle::IdleHandle {
                    cancel,
                    wake: Arc::new(Notify::new()),
                    task,
                },
            );
            assert!(
                !idle::idle_suppressed_due(account, Some(inbox)),
                "未登记 inbox 映射前不抑制"
            );
            idle::idle_inbox_map_for_test()
                .lock()
                .expect("map")
                .insert(account, inbox);
            assert!(
                idle::idle_suppressed_due(account, Some(inbox)),
                "存活 IDLE 抑制本账户 Inbox due"
            );
            assert!(
                !idle::idle_suppressed_due(account, Some(other)),
                "其他文件夹不抑制"
            );
            assert!(
                !idle::idle_suppressed_due(account, None),
                "整账户目标不抑制"
            );
            idle::stop_account(account);
            assert!(
                !idle::idle_suppressed_due(account, Some(inbox)),
                "停止后 due 恢复轮询"
            );
        })
        .await;
}

#[test]
fn due_scan_needed_skips_idle_suppressed_and_uses_fallback() {
    let account = Uuid::new_v4();
    let inbox = Uuid::new_v4();
    let now = Instant::now();
    let mut due: HashMap<ScheduleKey, Instant> = HashMap::new();
    due.insert(
        (account, Some(inbox)),
        now.checked_sub(Duration::from_secs(30))
            .expect("test clock"),
    );
    // 全部被 IDLE 抑制 + 刚扫过：不需要扫描（旧实现 due.is_empty/任意到期会每 5s 全扫）。
    assert!(
        !due_scan_needed(
            &due,
            Some(
                now.checked_sub(Duration::from_secs(10))
                    .expect("test clock")
            ),
            now,
            |_, _| true
        ),
        "仅被抑制的到期 due 不得触发全扫"
    );
    // 未被抑制的到期 due 触发扫描。
    assert!(due_scan_needed(
        &due,
        Some(
            now.checked_sub(Duration::from_secs(10))
                .expect("test clock")
        ),
        now,
        |_, _| false
    ));
    // 60s 兜底：即便全抑制也按周期拾取账户/配置变更。
    assert!(due_scan_needed(
        &due,
        Some(now.checked_sub(Duration::from_mins(2)).expect("test clock")),
        now,
        |_, _| true
    ));
    // 空 due + 未扫过 → 首次全扫；空 due + 刚扫过 → 不扫（无 due.is_empty() 常扫）。
    assert!(due_scan_needed(&HashMap::new(), None, now, |_, _| false));
    assert!(!due_scan_needed(
        &HashMap::new(),
        Some(now.checked_sub(Duration::from_secs(5)).expect("test clock")),
        now,
        |_, _| false
    ));
    // 未来 due 不触发。
    let mut future_due: HashMap<ScheduleKey, Instant> = HashMap::new();
    future_due.insert((account, None), now + Duration::from_mins(5));
    assert!(!due_scan_needed(
        &future_due,
        Some(now.checked_sub(Duration::from_secs(5)).expect("test clock")),
        now,
        |_, _| false
    ));
}
