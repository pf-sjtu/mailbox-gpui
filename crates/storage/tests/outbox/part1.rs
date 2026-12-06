use super::*;

#[test]
fn outbox_persists_pending_operations_fifo_and_marks_done() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let first = outbox_operation(
        account.id,
        OutboxOperationKind::Send,
        r#"{"subject":"first"}"#,
    );
    let second = outbox_operation(
        account.id,
        OutboxOperationKind::SetFlags,
        r#"{"seen":true}"#,
    );

    store
        .enqueue_outbox_operation(&first)
        .expect("first enqueues");
    store
        .enqueue_outbox_operation(&second)
        .expect("second enqueues");

    let pending = store
        .list_pending_outbox_operations(10)
        .expect("pending lists");
    assert_eq!(
        pending
            .iter()
            .map(|operation| operation.id)
            .collect::<Vec<_>>(),
        vec![first.id, second.id]
    );

    store
        .mark_outbox_operation_succeeded(first.id)
        .expect("first completes");

    let pending = store
        .list_pending_outbox_operations(10)
        .expect("pending lists");
    assert_eq!(pending, vec![second]);
}

#[test]
fn outbox_retry_keeps_operation_pending_and_tracks_error() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let operation = outbox_operation(
        account.id,
        OutboxOperationKind::Move,
        r#"{"target":"inbox"}"#,
    );

    store
        .enqueue_outbox_operation(&operation)
        .expect("operation enqueues");
    store
        .mark_outbox_operation_retry(operation.id, r#"{"code":"NETWORK_TIMEOUT"}"#)
        .expect("retry records");

    let pending = store
        .list_pending_outbox_operations(10)
        .expect("pending lists");

    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].status, OutboxOperationStatus::Pending);
    assert_eq!(pending[0].retry_count, 1);
    assert_eq!(
        pending[0].last_error_json.as_deref(),
        Some(r#"{"code":"NETWORK_TIMEOUT"}"#)
    );
}

#[test]
fn outbox_retry_waits_for_bounded_exponential_backoff_before_becoming_due() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let operation = outbox_operation(account.id, OutboxOperationKind::Move, r"{}");
    store
        .enqueue_outbox_operation(&operation)
        .expect("operation enqueues");

    store
        .mark_outbox_operation_retry_at(operation.id, r#"{\"code\":\"NETWORK_TIMEOUT\"}"#, 100, 0)
        .expect("retry records");

    assert!(
        store
            .list_due_outbox_operations(104, 10)
            .expect("not due yet")
            .is_empty()
    );
    let due = store
        .list_due_outbox_operations(105, 10)
        .expect("first retry is due");
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].id, operation.id);
}

#[test]
fn due_outbox_selection_gives_each_account_its_oldest_operation_first() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let first_account = seed_account(&store);
    let second_account = seed_account(&store);
    let first = outbox_operation(first_account.id, OutboxOperationKind::SetFlags, r"{}");
    let blocked_by_first = outbox_operation(first_account.id, OutboxOperationKind::Move, r"{}");
    let other_account = outbox_operation(second_account.id, OutboxOperationKind::SetFlags, r"{}");
    for operation in [&first, &blocked_by_first, &other_account] {
        store
            .enqueue_outbox_operation(operation)
            .expect("operation enqueues");
    }

    let due = store
        .list_due_outbox_operations(0, 10)
        .expect("due operations list");
    assert_eq!(due, vec![first, other_account]);
}

#[test]
fn legacy_retries_are_held_for_remote_verification_until_explicitly_approved() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let operation = outbox_operation(account.id, OutboxOperationKind::Move, r"{}");
    store
        .enqueue_outbox_operation(&operation)
        .expect("operation enqueues");
    store
        .mark_outbox_operation_retry_at(operation.id, r#"{\"code\":\"TIMEOUT\"}"#, 0, 0)
        .expect("retry records");
    store
        .require_outbox_operation_remote_verification(
            operation.id,
            r#"{\"code\":\"OUTCOME_UNKNOWN\"}"#,
        )
        .expect("operation held");

    assert!(
        store
            .list_due_outbox_operations(300, 10)
            .expect("held operation is not due")
            .is_empty()
    );
    let review = store
        .list_outbox_operations_requiring_verification(10)
        .expect("review queue lists operation");
    assert_eq!(review.len(), 1);
    assert_eq!(review[0].id, operation.id);
    store
        .approve_outbox_operation_remote_retry(operation.id, 300)
        .expect("approval releases retry");
    let due = store
        .list_due_outbox_operations(300, 10)
        .expect("approved operation is due");
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].id, operation.id);
}

#[test]
fn outbox_stops_automatic_retries_after_five_attempts() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let operation = outbox_operation(account.id, OutboxOperationKind::Move, r"{}");
    store
        .enqueue_outbox_operation(&operation)
        .expect("operation enqueues");

    for attempt in 0..4 {
        store
            .mark_outbox_operation_retry_at(
                operation.id,
                r#"{\"code\":\"TIMEOUT\"}"#,
                1_000 + attempt * 300,
                0,
            )
            .expect("retry remains bounded");
    }
    store
        .mark_outbox_operation_retry_at(operation.id, r#"{\"code\":\"TIMEOUT\"}"#, 3_000, 0)
        .expect("fifth failure is recorded");

    assert!(
        store
            .list_pending_outbox_operations(10)
            .expect("pending list")
            .is_empty()
    );
}

#[test]
fn reconciliation_marks_known_done_requeues_confirmed_not_applied_and_cools_unknown() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let done = outbox_operation(account.id, OutboxOperationKind::Move, r"{}");
    let retry = outbox_operation(account.id, OutboxOperationKind::SetFlags, r"{}");
    let unknown = outbox_operation(account.id, OutboxOperationKind::Delete, r"{}");
    for operation in [&done, &retry, &unknown] {
        store.enqueue_outbox_operation(operation).expect("enqueues");
        store
            .require_outbox_operation_remote_verification(operation.id, r#"{"code":"UNKNOWN"}"#)
            .expect("holds");
    }
    store
        .apply_outbox_reconciliation_result(done.id, OutboxReconciliationResult::KnownDone, 100)
        .expect("done");
    store
        .apply_outbox_reconciliation_result(
            retry.id,
            OutboxReconciliationResult::ConfirmedNotApplied,
            100,
        )
        .expect("retry");
    store
        .apply_outbox_reconciliation_result(
            unknown.id,
            OutboxReconciliationResult::Unknown {
                reason_code: "OUTBOX_COORDINATES_MISSING".to_owned(),
            },
            100,
        )
        .expect("unknown cools");
    assert_eq!(
        store
            .list_due_outbox_operations(100, 10)
            .expect("retry due")
            .iter()
            .map(|op| op.id)
            .collect::<Vec<_>>(),
        vec![retry.id]
    );
    assert!(
        store
            .list_due_outbox_reconciliation_operations(100, 10)
            .expect("unknown cooled")
            .is_empty()
    );
    store
        .mark_outbox_operation_succeeded(retry.id)
        .expect("retry completes before later account item");
    assert_eq!(
        store
            .list_due_outbox_reconciliation_operations(86_500, 10)
            .expect("unknown later")[0]
            .id,
        unknown.id
    );
}

#[test]
fn outbox_persists_append_draft_operations() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let operation = outbox_operation(
        account.id,
        OutboxOperationKind::AppendDraft,
        r#"{"message_id":"local-draft"}"#,
    );

    store
        .enqueue_outbox_operation(&operation)
        .expect("append draft enqueues");

    let pending = store
        .list_pending_outbox_operations(10)
        .expect("pending lists");

    assert_eq!(pending, vec![operation]);
}

#[test]
fn scheduled_sends_can_be_inserted_cancelled_and_listed_when_due() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let draft_message_id = seed_draft(&store, &account);
    let due = scheduled_send(account.id, draft_message_id, 100);
    let later = scheduled_send(account.id, draft_message_id, 200);

    store.insert_scheduled_send(&due).expect("due inserts");
    store.insert_scheduled_send(&later).expect("later inserts");

    let due_now = store
        .list_due_scheduled_sends(100, 10)
        .expect("due scheduled sends list");
    assert_eq!(due_now, vec![due.clone()]);

    store
        .cancel_scheduled_send(due.id)
        .expect("scheduled send cancels");

    assert!(
        store
            .list_due_scheduled_sends(300, 10)
            .expect("due scheduled sends list")
            .iter()
            .all(|scheduled| scheduled.id != due.id)
    );

    let sent = scheduled_send(account.id, draft_message_id, 100);
    store
        .insert_scheduled_send(&sent)
        .expect("sent task inserts");
    assert!(
        store
            .claim_scheduled_send(sent.id)
            .expect("claim before sent")
    );
    store
        .update_scheduled_send_status(sent.id, ScheduledSendStatus::Sent, None)
        .expect("scheduled send marks sent");
    assert!(
        store
            .list_due_scheduled_sends(300, 10)
            .expect("due scheduled sends list")
            .iter()
            .all(|scheduled| scheduled.id != sent.id)
    );
}

#[test]
fn cancel_scheduled_send_rejects_already_claimed_task() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let draft_message_id = seed_draft(&store, &account);
    let due = scheduled_send(account.id, draft_message_id, 100);
    store.insert_scheduled_send(&due).expect("due inserts");
    assert!(store.claim_scheduled_send(due.id).expect("claim"));

    let error = store
        .cancel_scheduled_send(due.id)
        .expect_err("sending task cannot be cancelled");
    assert!(error.to_string().contains("SCHEDULED_SEND_NOT_CANCELLABLE"));
}

#[test]
fn release_scheduled_send_claim_returns_task_to_pending() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let draft_message_id = seed_draft(&store, &account);
    let due = scheduled_send(account.id, draft_message_id, 100);
    store.insert_scheduled_send(&due).expect("due inserts");
    assert!(store.claim_scheduled_send(due.id).expect("claim"));
    assert!(
        store
            .release_scheduled_send_claim(due.id)
            .expect("release claim")
    );
    assert!(store.claim_scheduled_send(due.id).expect("reclaim"));
}
