use super::*;
use crate::outbox::*;

#[tokio::test]
async fn executor_dispatches_move_and_flags_to_backend() {
    let backend = Arc::new(RecordingBackend::default());
    let executor = BackendOutboxExecutor::new(SingleBackendResolver(backend.clone()));
    let account = Uuid::new_v4();
    let message = Uuid::new_v4();
    let folder = Uuid::new_v4();
    executor
        .replay_outbox_operation(&op_with_payload(
            account,
            OutboxOperationKind::Move,
            &serde_json::json!({"message_id": message, "target_folder_id": folder}),
        ))
        .await
        .expect("move replays");
    executor
        .replay_outbox_operation(&op_with_payload(
            account,
            OutboxOperationKind::SetFlags,
            &serde_json::json!({"message_id": message, "add_keywords": ["$Seen"]}),
        ))
        .await
        .expect("flags replay");
    assert_eq!(backend.moved.lock().unwrap().len(), 1);
    assert_eq!(backend.flagged.lock().unwrap().len(), 1);
    // Send 已由 SMTP/EWS 路径处理；回放不得再报成功以免毒任务被标 done。
    let send_error = executor
        .replay_outbox_operation(&op_with_payload(
            account,
            OutboxOperationKind::Send,
            &serde_json::json!({}),
        ))
        .await
        .expect_err("send must not be a silent success");
    assert!(send_error.to_string().contains("OUTBOX_SEND_NOT_WIRED"));
}

#[tokio::test]
async fn replay_marks_successful_operations_done() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let operation = outbox_operation(account.id, OutboxOperationKind::Send);
    store
        .enqueue_outbox_operation(&operation)
        .expect("operation enqueues");
    let executor = RecordingReplayExecutor::default();

    let report = replay_pending_outbox(&store, &executor, OutboxReplayPolicy::default())
        .await
        .expect("outbox replays");

    assert_eq!(report.attempted, 1);
    assert_eq!(report.succeeded, 1);
    assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());
    assert_eq!(executor.seen_ids(), vec![operation.id]);
}

#[tokio::test]
async fn replay_records_retryable_failures_without_dropping_operation() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let operation = outbox_operation(account.id, OutboxOperationKind::Move);
    store
        .enqueue_outbox_operation(&operation)
        .expect("operation enqueues");
    let executor = RecordingReplayExecutor {
        failure: Some(AppError::Network {
            code: "NETWORK_TIMEOUT".to_owned(),
            message: "timeout".to_owned(),
            retryable: true,
        }),
        ..Default::default()
    };

    let report = replay_pending_outbox(&store, &executor, OutboxReplayPolicy::default())
        .await
        .expect("outbox replay records retry");
    let pending = store
        .list_pending_outbox_operations(10)
        .expect("pending lists");

    assert_eq!(report.attempted, 1);
    assert_eq!(report.retried, 1);
    assert_eq!(report.failed, 0);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].status, OutboxOperationStatus::Pending);
    assert_eq!(pending[0].retry_count, 1);
    assert!(
        pending[0]
            .last_error_json
            .as_deref()
            .unwrap()
            .contains("NETWORK_TIMEOUT")
    );
}

#[tokio::test]
async fn replay_marks_permanent_failures_failed() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let operation = outbox_operation(account.id, OutboxOperationKind::Delete);
    store
        .enqueue_outbox_operation(&operation)
        .expect("operation enqueues");
    let executor = RecordingReplayExecutor {
        failure: Some(AppError::validation(
            "OUTBOX_DELETE_REQUIRES_EXPUNGE",
            "not wired",
        )),
        ..Default::default()
    };

    let report = replay_pending_outbox(&store, &executor, OutboxReplayPolicy::default())
        .await
        .expect("outbox replay records failed");

    assert_eq!(report.attempted, 1);
    assert_eq!(report.retried, 0);
    assert_eq!(report.failed, 1);
    assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());
}

#[derive(Default)]
struct RecordingReplayExecutor {
    seen: Mutex<Vec<Uuid>>,
    failure: Option<AppError>,
}

#[async_trait]
impl OutboxReplayExecutor for RecordingReplayExecutor {
    async fn replay_outbox_operation(&self, operation: &OutboxOperation) -> AppResult<()> {
        self.seen.lock().expect("seen lock").push(operation.id);
        if let Some(error) = self.failure.clone() {
            Err(error)
        } else {
            Ok(())
        }
    }
}

impl RecordingReplayExecutor {
    fn seen_ids(&self) -> Vec<Uuid> {
        self.seen.lock().expect("seen lock").clone()
    }
}
