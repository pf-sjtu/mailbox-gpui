use super::*;

use mailbox_core::OutboxOperationStatus;
mod uncertain_write;
mod verification;

#[tokio::test]
async fn scheduled_account_gate_skips_busy_account_without_delaying_other_accounts() {
    let busy = Uuid::new_v4();
    let _held = crate::runtime::acquire_account(busy).await.unwrap();
    let busy_result = super::scheduled::acquire_scheduled_account(busy);
    assert_eq!(busy_result.unwrap_err(), "SCHEDULED_ACCOUNT_BUSY");
    let _free = super::scheduled::acquire_scheduled_account(Uuid::new_v4())
        .expect("another account remains schedulable");
}

#[tokio::test]
async fn blocked_outbox_does_not_block_scheduled_rounds() {
    let scans = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = scans.clone();
    let scheduled = async move {
        observed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    };
    let _ = tokio::time::timeout(
        Duration::from_millis(30),
        run_background_workers(std::future::pending(), scheduled),
    )
    .await;
    assert_eq!(
        scans.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "a stalled outbox must not prevent the scheduled worker from polling"
    );
}

#[tokio::test]
async fn periodic_scheduled_worker_survives_a_round_error() {
    let rounds = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = rounds.clone();
    let resumed = Arc::new(tokio::sync::Notify::new());
    let signal = resumed.clone();
    let worker = periodic_worker(Duration::from_millis(1), move || {
        let round = observed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if round == 0 {
            Err("synthetic claim failure".to_owned())
        } else {
            signal.notify_one();
            Ok(())
        }
    });
    tokio::time::timeout(Duration::from_secs(2), async {
        tokio::select! { () = worker => panic!("worker exited"), () = resumed.notified() => {} }
    })
    .await
    .expect("scheduled worker resumes after error");
    assert!(
        rounds.load(std::sync::atomic::Ordering::SeqCst) >= 2,
        "a failed scan/claim must not stop subsequent scheduled scans"
    );
}

struct LockingReplayExecutor {
    store: Arc<Mutex<MailboxStore>>,
}

#[async_trait]
impl OutboxReplayExecutor for LockingReplayExecutor {
    async fn replay_outbox_operation(&self, _operation: &OutboxOperation) -> AppResult<()> {
        let _guard = self.store.lock().map_err(|error| AppError::Internal {
            code: "TEST_STORE_LOCK".to_owned(),
            message: error.to_string(),
            retryable: false,
        })?;
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replay_releases_store_lock_before_executor_and_marks_success() {
    let store = Arc::new(Mutex::new(
        MailboxStore::open(":memory:").expect("store opens"),
    ));
    let account_id = Uuid::new_v4();
    store
        .lock()
        .expect("store lock")
        .insert_account(&mailbox_core::Account {
            id: account_id,
            email: "outbox-test@example.com".to_owned(),
            display_name: "Outbox Test".to_owned(),
            protocol: ProtocolKind::ImapSmtp,
            auth_type: mailbox_core::AuthType::AppPassword,
            status: mailbox_core::AccountStatus::Active,
        })
        .expect("account inserts");
    let operation = OutboxOperation {
        id: Uuid::new_v4(),
        account_id,
        kind: OutboxOperationKind::Send,
        payload_json: "{}".to_owned(),
        status: OutboxOperationStatus::Pending,
        retry_count: 0,
        last_error_json: None,
    };
    store
        .lock()
        .expect("store lock")
        .enqueue_outbox_operation(&operation)
        .expect("operation enqueues");

    let executor = LockingReplayExecutor {
        store: Arc::clone(&store),
    };
    let report = tokio::time::timeout(
        Duration::from_secs(2),
        replay_pending_outbox_unlocked(&store, &executor, OutboxReplayPolicy::default()),
    )
    .await
    .expect("replay must not deadlock")
    .expect("replay succeeds");

    assert_eq!(report.attempted, 1);
    assert_eq!(report.succeeded, 1);
    assert!(
        store
            .lock()
            .expect("store lock")
            .list_pending_outbox_operations(10)
            .expect("pending lists")
            .is_empty()
    );
}
