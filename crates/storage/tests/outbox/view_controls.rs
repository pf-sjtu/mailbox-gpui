use super::*;
use mailbox_storage::OutboxControl;

#[test]
fn queue_controls_are_account_scoped_and_never_replay_an_unknown_write() {
    let store = MailboxStore::open(":memory:").unwrap();
    let owner = seed_account(&store);
    let operation = OutboxOperation {
        id: Uuid::new_v4(),
        account_id: owner.id,
        kind: OutboxOperationKind::SetFlags,
        payload_json: "{}".to_owned(),
        status: OutboxOperationStatus::Pending,
        retry_count: 0,
        last_error_json: None,
    };
    store.enqueue_outbox_operation(&operation).unwrap();
    assert!(
        store
            .claim_due_outbox_operation(operation.id, "fixture", i64::MAX)
            .unwrap()
    );
    assert!(
        store
            .control_outbox_operation(owner.id, operation.id, OutboxControl::Discard)
            .is_err()
    );
    store
        .require_outbox_operation_remote_verification(operation.id, r#"{"code":"FIXTURE"}"#)
        .unwrap();
    for time in 0..10 {
        store
            .apply_outbox_reconciliation_result(
                operation.id,
                OutboxReconciliationResult::Unknown {
                    reason_code: "FIXTURE".to_owned(),
                },
                time,
            )
            .unwrap();
    }
    assert!(
        store
            .control_outbox_operation(owner.id, operation.id, OutboxControl::Retry)
            .is_err()
    );
    assert!(
        store
            .control_outbox_operation(Uuid::new_v4(), operation.id, OutboxControl::Discard)
            .is_err()
    );
    store
        .control_outbox_operation(owner.id, operation.id, OutboxControl::Verify)
        .unwrap();
    let queue = store.active_compose_outbox_entries(owner.id).unwrap();
    assert_eq!(queue[0].verified_at, None, "manual priority is not a date");
    assert_eq!(
        queue[0]
            .verification_history
            .iter()
            .map(|entry| entry.epoch)
            .collect::<Vec<_>>(),
        (2..10).collect::<Vec<_>>()
    );
    assert!(
        store
            .list_due_outbox_operations(i64::MAX, 10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store
            .list_due_outbox_reconciliation_operations(0, 10)
            .unwrap()[0]
            .id,
        operation.id
    );
    store
        .control_outbox_operation(owner.id, operation.id, OutboxControl::Discard)
        .unwrap();
    assert!(
        store
            .active_compose_outbox_entries(owner.id)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .list_due_outbox_reconciliation_operations(i64::MAX, 10)
            .unwrap()
            .is_empty()
    );
}
