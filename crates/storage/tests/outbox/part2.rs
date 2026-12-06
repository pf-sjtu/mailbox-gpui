use super::*;

#[test]
fn outbox_only_coalesces_available_scalar_flags_without_crossing_move_or_claim() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let message = Uuid::new_v4();
    let flag = |seen| {
        outbox_operation(
            account.id,
            OutboxOperationKind::SetFlags,
            &serde_json::json!({ "message_id": message, "seen": seen }).to_string(),
        )
    };
    let first = flag(true);
    let second = flag(false);
    store.enqueue_outbox_operation(&first).expect("first flag");
    store
        .enqueue_outbox_operation(&second)
        .expect("second flag");
    let queued = store.list_pending_outbox_operations(20).expect("queue");
    assert_eq!(
        queued.iter().map(|item| item.id).collect::<Vec<_>>(),
        [second.id]
    );

    let move_op = outbox_operation(
        account.id,
        OutboxOperationKind::Move,
        &serde_json::json!({ "message_id": message, "target_folder_id": Uuid::new_v4() })
            .to_string(),
    );
    let third = flag(true);
    store
        .enqueue_outbox_operations(&[move_op.clone(), third.clone()])
        .expect("move and flag");
    assert_eq!(
        store
            .list_pending_outbox_operations(20)
            .expect("queue")
            .len(),
        3
    );
    assert!(store.claim_outbox_operation(third.id).expect("claim"));
    let fourth = flag(false);
    store
        .enqueue_outbox_operation(&fourth)
        .expect("after claim");
    store
        .mark_outbox_operation_succeeded(third.id)
        .expect("claimed item survived");
    assert_eq!(
        store
            .list_pending_outbox_operations(20)
            .expect("queue")
            .len(),
        3
    );
}

#[test]
fn outbox_confirmation_and_rescheduling_never_replay_stale_work() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let draft = seed_draft(&store, &account);
    let scheduled = scheduled_send(account.id, draft, 200);
    store
        .insert_scheduled_send(&scheduled)
        .expect("insert schedule");
    let new_time = 4_102_444_800;
    store
        .reschedule_pending_send(account.id, scheduled.id, new_time)
        .expect("reschedule");
    assert!(
        !store
            .claim_due_scheduled_send(scheduled.id, 200, 300)
            .expect("old scan cannot claim")
    );
    assert!(
        store
            .claim_due_scheduled_send(scheduled.id, new_time, new_time)
            .expect("new scan claims")
    );
    assert!(
        store
            .reschedule_pending_send(account.id, scheduled.id, new_time + 1)
            .is_err()
    );
    let attempt = Uuid::new_v4();
    store
        .begin_compose_attempt(attempt, account.id, Some(draft), "<manual@example.test>")
        .expect("attempt");
    store
        .finish_compose_attempt(attempt, None, Some(("SMTP_SEND_UNKNOWN", true)))
        .expect("quarantine");
    assert!(
        store
            .resolve_compose_attempt_manually(attempt, Uuid::new_v4(), true)
            .is_err()
    );
    assert!(
        store
            .compose_outbox_entries(account.id)
            .expect("outbox")
            .iter()
            .any(|entry| entry.kind == "send" && entry.status == "needs_verification")
    );
    store
        .resolve_compose_attempt_manually(attempt, account.id, true)
        .expect("manual confirmation");
    assert_eq!(
        store.scheduled_send(scheduled.id).expect("task").status,
        ScheduledSendStatus::Sent
    );
    assert!(
        store
            .resolve_compose_attempt_manually(attempt, account.id, false)
            .is_err()
    );
    assert!(
        store
            .list_due_scheduled_sends(new_time + 60, 5)
            .expect("due")
            .is_empty()
    );
}

#[test]
fn automatic_rule_send_receipt_blocks_repeat_after_acknowledgement() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let attempt = Uuid::new_v4();
    let request = "rule:forward:source:destination";
    assert!(
        store
            .begin_recoverable_compose_attempt(
                attempt,
                account.id,
                None,
                "<rule@example.test>",
                request,
                None,
                None,
                true,
            )
            .expect("reserve")
            .is_none()
    );
    store
        .finish_compose_attempt(attempt, None, Some(("SMTP_SEND_UNKNOWN", true)))
        .expect("quarantine");
    assert!(
        store
            .find_duplicate_compose_attempt(account.id, request)
            .is_err()
    );
    store
        .resolve_compose_attempt_manually(attempt, account.id, true)
        .expect("verify");
    assert_eq!(
        store
            .find_duplicate_compose_attempt(account.id, request)
            .expect("lookup")
            .expect("known acceptance remains a barrier")
            .id,
        attempt
    );
}

#[test]
fn v44_migration_keeps_v43_send_attempts() {
    let dir = tempfile::tempdir().expect("test directory");
    let path = dir.path().join("old.sqlite");
    let store = MailboxStore::open(&path).expect("create fixture");
    let account = seed_account(&store);
    let draft = seed_draft(&store, &account);
    let previous = Uuid::new_v4();
    store
        .begin_compose_attempt(previous, account.id, Some(draft), "<old@example.test>")
        .expect("legacy attempt");
    drop(store);
    super::legacy_search::rewrite(&path, 43);
    let fixture = rusqlite::Connection::open(&path).expect("make v43 fixture");
    fixture
        .execute_batch(
            "DROP TABLE compose_send_recovery;
         DELETE FROM schema_migrations WHERE version >= 44;",
        )
        .expect("restore v43 schema");
    drop(fixture);
    let upgraded = MailboxStore::open(&path).expect("upgrade fixture");
    assert_eq!(
        upgraded.schema_version().expect("version"),
        mailbox_storage::SCHEMA_VERSION
    );
    let blocked = upgraded
        .begin_recoverable_compose_attempt(
            Uuid::new_v4(),
            account.id,
            Some(draft),
            "<would-repeat@example.test>",
            "v44 fingerprint",
            None,
            None,
            false,
        )
        .err()
        .expect("legacy sending attempt still blocks same draft");
    assert!(blocked.to_string().contains("COMPOSE_OUTCOME_UNKNOWN"));
}

#[test]
fn direct_send_receipt_and_unknown_survive_reopen_without_a_draft() {
    let dir = tempfile::tempdir().expect("test directory");
    let path = dir.path().join("compose.sqlite");
    let store = MailboxStore::open(&path).expect("storage opens");
    let account = seed_account(&store);
    let accepted = Uuid::new_v4();
    let unknown = Uuid::new_v4();
    let reference = "messages/accepted/body.emlpart";
    let lost_ref = "messages/unknown/body.emlpart";
    for (attempt, rfc_id, request, body) in [
        (
            accepted,
            "<accepted@example.test>",
            "same request",
            reference,
        ),
        (
            unknown,
            "<timeout@example.test>",
            "timeout request",
            lost_ref,
        ),
    ] {
        assert!(
            store
                .begin_recoverable_compose_attempt(
                    attempt,
                    account.id,
                    None,
                    rfc_id,
                    request,
                    Some(body),
                    None,
                    false,
                )
                .expect("independent send may start")
                .is_none()
        );
    }
    store
        .finish_compose_attempt(accepted, Some("<accepted@example.test>"), None)
        .expect("acceptance persists before native reply");
    drop(store);
    let raw = rusqlite::Connection::open(&path).expect("test clock");
    raw.execute(
        "UPDATE compose_send_attempts SET updated_at = '2000-01-01 00:00:00'",
        [],
    )
    .expect("age attempts without sleeping");
    drop(raw);

    let reopened = MailboxStore::open(&path).expect("reopen");
    reopened
        .quarantine_stale_compose_attempts()
        .expect("detect interrupted attempts");
    let replay = reopened
        .begin_recoverable_compose_attempt(
            Uuid::new_v4(),
            account.id,
            None,
            "<another@example.test>",
            "same request",
            None,
            None,
            false,
        )
        .expect("return stored receipt")
        .expect("acceptance is replayed");
    assert_eq!(replay.id, accepted);
    assert_eq!(replay.remote_message_id, "<accepted@example.test>");
    let blocked = reopened
        .begin_recoverable_compose_attempt(
            Uuid::new_v4(),
            account.id,
            Some(seed_draft(&reopened, &account)),
            "<duplicate@example.test>",
            "timeout request",
            None,
            None,
            false,
        )
        .err()
        .expect("later autosave does not bypass fingerprint guard");
    assert!(blocked.to_string().contains("COMPOSE_OUTCOME_UNKNOWN"));
    verify_recoverable_send_snapshots(&reopened, accepted, unknown, reference, lost_ref);
    verify_receipt_acknowledgement_and_account_removal(&reopened, &account, accepted, lost_ref);
}

fn verify_receipt_acknowledgement_and_account_removal(
    reopened: &MailboxStore,
    account: &Account,
    accepted: Uuid,
    lost_ref: &str,
) {
    reopened
        .acknowledge_compose_receipt(accepted)
        .expect("user saw receipt");
    assert!(
        reopened
            .begin_recoverable_compose_attempt(
                Uuid::new_v4(),
                account.id,
                None,
                "<deliberate@example.test>",
                "same request",
                None,
                None,
                false,
            )
            .expect("identical new message may start after acknowledgement")
            .is_none()
    );
    assert!(
        reopened
            .account_blob_refs(account.id)
            .expect("account-owned snapshots")
            .contains(&lost_ref.to_owned())
    );
    reopened.delete_account(account.id).expect("delete account");
    assert!(
        !reopened
            .blob_ref_still_used(lost_ref)
            .expect("deleted account releases its snapshot")
    );
}

fn verify_recoverable_send_snapshots(
    reopened: &MailboxStore,
    accepted: Uuid,
    unknown: Uuid,
    reference: &str,
    lost_ref: &str,
) {
    let repairs = reopened.list_compose_repairs(8).expect("local repair list");
    assert_eq!(repairs.len(), 1);
    assert_eq!(repairs[0].id, accepted);
    assert_eq!(repairs[0].snapshot_ref.as_deref(), Some(reference));
    assert!(
        reopened
            .blob_ref_still_used(reference)
            .expect("repair snapshot is protected")
    );
    assert!(
        reopened
            .filter_orphaned_blob_refs(&[reference.to_owned(), lost_ref.to_owned()])
            .expect("GC filter")
            .is_empty()
    );
    reopened
        .record_compose_local_repairs(accepted, None)
        .expect("repair finishes");
    assert_eq!(
        reopened
            .release_compose_recovery_snapshot(accepted)
            .expect("release")
            .as_deref(),
        Some(reference)
    );
    assert_eq!(
        reopened
            .filter_orphaned_blob_refs(&[reference.to_owned()])
            .expect("GC filter"),
        [reference.to_owned()]
    );
    assert!(
        reopened
            .release_compose_recovery_snapshot(unknown)
            .expect("release gate")
            .is_none()
    );
}

#[test]
fn stale_sending_scheduled_sends_require_verification_without_resend() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let draft_message_id = seed_draft(&store, &account);
    let stuck = scheduled_send(account.id, draft_message_id, 100);
    let still_pending = scheduled_send(account.id, draft_message_id, 100);
    store.insert_scheduled_send(&stuck).expect("stuck inserts");
    store
        .insert_scheduled_send(&still_pending)
        .expect("pending inserts");
    assert!(store.claim_scheduled_send(stuck.id).expect("claim"));

    let failed = store
        .fail_stale_scheduled_sends(0)
        .expect("stale sending fails");
    assert_eq!(failed, 1);
    assert_eq!(
        store
            .scheduled_send(stuck.id)
            .expect("state persists")
            .status,
        ScheduledSendStatus::NeedsVerification
    );
    assert!(
        !store
            .claim_scheduled_send(stuck.id)
            .expect("stuck not reclaimable")
    );
    let due = store
        .list_due_scheduled_sends(300, 10)
        .expect("due lists remaining pending");
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].id, still_pending.id);
}

#[test]
fn compose_attempt_unknown_and_accepted_block_a_second_send_from_the_same_draft() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let draft = seed_draft(&store, &account);
    let attempt = uuid::Uuid::new_v4();
    store
        .begin_compose_attempt(attempt, account.id, Some(draft), "<lost@example.test>")
        .expect("attempt persists before network");
    store
        .finish_compose_attempt(attempt, None, Some(("SMTP_SEND_UNKNOWN", true)))
        .expect("unknown outcome persists");
    assert!(
        store
            .begin_compose_attempt(
                uuid::Uuid::new_v4(),
                account.id,
                Some(draft),
                "<dupe@example.test>",
            )
            .is_err()
    );

    let account = seed_account(&store);
    let another_draft = seed_draft(&store, &account);
    let scheduled = scheduled_send(account.id, another_draft, 100);
    store
        .insert_scheduled_send(&scheduled)
        .expect("schedule persists");
    assert!(
        store
            .claim_scheduled_send(scheduled.id)
            .expect("schedule claims")
    );
    let accepted = uuid::Uuid::new_v4();
    store
        .begin_compose_attempt(
            accepted,
            account.id,
            Some(another_draft),
            "<accepted@example.test>",
        )
        .expect("another attempt persists");
    store
        .finish_compose_attempt(accepted, Some("<accepted@example.test>"), None)
        .expect("server receipt persists");
    store
        .record_compose_local_repairs(accepted, Some("COMPOSE_SENT_COPY_FAILED"))
        .expect("local repair fault persists");
    assert_eq!(
        store
            .fail_stale_scheduled_sends(0)
            .expect("stale status recovers"),
        0
    );
    assert_eq!(
        store
            .scheduled_send(scheduled.id)
            .expect("schedule reads")
            .status,
        ScheduledSendStatus::Sent
    );
    assert!(
        store
            .begin_compose_attempt(
                uuid::Uuid::new_v4(),
                account.id,
                Some(another_draft),
                "<duplicate@example.test>",
            )
            .is_err()
    );
}

#[test]
fn draft_snapshot_keeps_old_body_if_schedule_write_fails() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let id = seed_draft(&store, &account);
    let existing_task = scheduled_send(account.id, id, 100);
    store
        .insert_scheduled_send(&existing_task)
        .expect("schedule inserts");
    store
        .set_message_body_ref(id, "previous-body")
        .expect("body reference inserts");
    let mut message = store.message_envelope(id).expect("draft reads");
    let old_subject = message.subject.clone();
    message.subject = "replacement".to_owned();
    let document = mailbox_storage::SearchDocument {
        message_id: id,
        sender: &message.from.address,
        recipients: "",
        subject: &message.subject,
        body: "new body",
        attachment_name: "",
    };
    let result = store.commit_compose_snapshot(
        &message,
        Some(Some("previous-body")),
        "replacement-body",
        &[],
        &document,
        None,
        Some(&existing_task),
        None,
    );
    assert!(result.is_err());
    assert_eq!(
        store.message_envelope(id).expect("draft reads").subject,
        old_subject
    );
    assert_eq!(
        store
            .message_body_ref(id)
            .expect("body ref reads")
            .as_deref(),
        Some("previous-body")
    );
}

#[test]
fn stale_sending_with_remote_id_is_marked_sent_not_failed() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let draft_message_id = seed_draft(&store, &account);
    let sent = scheduled_send(account.id, draft_message_id, 100);
    store.insert_scheduled_send(&sent).expect("sent inserts");
    assert!(store.claim_scheduled_send(sent.id).expect("claim"));
    assert!(
        store
            .record_scheduled_send_remote_id(sent.id, "<smtp-id@example.com>")
            .expect("remote id records")
    );

    let failed = store
        .fail_stale_scheduled_sends(0)
        .expect("stale sending with remote id promotes");
    assert_eq!(failed, 0);
    let recorded = store.scheduled_send(sent.id).expect("task reads");
    assert_eq!(recorded.status, ScheduledSendStatus::Sent);
    assert_eq!(
        recorded.remote_message_id.as_deref(),
        Some("<smtp-id@example.com>")
    );
}

#[test]
fn claim_outbox_operation_is_exclusive_and_stale_running_returns_to_pending() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let operation = outbox_operation(
        account.id,
        OutboxOperationKind::SetFlags,
        r#"{"message_id":"00000000-0000-0000-0000-000000000001","seen":true}"#,
    );
    store
        .enqueue_outbox_operation(&operation)
        .expect("operation enqueues");
    assert!(store.claim_outbox_operation(operation.id).expect("claim"));
    assert!(
        !store
            .claim_outbox_operation(operation.id)
            .expect("second claim rejected")
    );
    assert!(
        store
            .list_pending_outbox_operations(10)
            .expect("pending lists")
            .is_empty()
    );
    assert_eq!(
        store
            .release_stale_outbox_running(0)
            .expect("release stale"),
        1
    );
    assert_eq!(
        store
            .list_pending_outbox_operations(10)
            .expect("pending after release")
            .len(),
        1
    );
}

#[test]
fn update_scheduled_send_status_rejects_pending_to_sent() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let draft_message_id = seed_draft(&store, &account);
    let due = scheduled_send(account.id, draft_message_id, 100);
    store.insert_scheduled_send(&due).expect("due inserts");
    let error = store
        .update_scheduled_send_status(due.id, ScheduledSendStatus::Sent, None)
        .expect_err("pending cannot jump to sent");
    assert!(error.to_string().contains("SCHEDULED_SEND_STATUS_CONFLICT"));
}
