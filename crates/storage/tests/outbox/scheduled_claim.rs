use super::*;
use rusqlite::Connection;

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "同一认领的过期、重开及两连接争用需要顺序校验"
)]
fn stale_claim_distinguishes_unregistered_attempt_from_legacy_state() {
    let temp = tempfile::tempdir().expect("test profile");
    let path = temp.path().join("mailbox.sqlite");
    let store = MailboxStore::open(&path).expect("stores opens");
    let account = seed_account(&store);
    let draft = seed_draft(&store, &account);
    let owned = scheduled_send(account.id, draft, 200);
    let legacy = scheduled_send(account.id, draft, 210);
    let receiver = MailboxStore::open(&path).expect("independent writer");
    for task in [&owned, &legacy] {
        store.insert_scheduled_send(task).expect("task inserts");
    }
    let old_token = Uuid::new_v4();
    assert!(
        store
            .claim_due_scheduled_send_with_attempt(owned.id, 200, 220, old_token)
            .unwrap()
    );
    assert!(
        !receiver
            .claim_due_scheduled_send_with_attempt(owned.id, 200, 220, Uuid::new_v4())
            .unwrap()
    );
    assert!(store.claim_scheduled_send(legacy.id).unwrap());
    let sql = Connection::open(&path).expect("test fixture writer");
    sql.execute(
        "UPDATE scheduled_sends SET updated_at = datetime('now', '-31 minutes') WHERE id = ?1",
        [owned.id.to_string()],
    )
    .unwrap();
    assert!(
        store
            .begin_claimed_scheduled_send_attempt(
                &owned,
                old_token,
                "<expired@example.test>",
                None,
                None
            )
            .err()
            .unwrap()
            .to_string()
            .contains("SCHEDULED_SEND_CLAIM_LOST")
    );
    drop(store);
    receiver.fail_stale_scheduled_sends(0).expect("recover");
    let reopened = MailboxStore::open(&path).expect("reopen");
    assert_eq!(
        reopened.scheduled_send(owned.id).unwrap().status,
        ScheduledSendStatus::Pending
    );
    assert_eq!(
        reopened.scheduled_send(legacy.id).unwrap().status,
        ScheduledSendStatus::NeedsVerification
    );
    let new_token = Uuid::new_v4();
    assert!(
        reopened
            .claim_due_scheduled_send_with_attempt(owned.id, 200, 220, new_token)
            .unwrap()
    );
    assert!(
        !receiver
            .release_claimed_scheduled_send(owned.id, old_token)
            .unwrap()
    );
    assert!(
        receiver
            .update_claimed_scheduled_send_status(
                owned.id,
                old_token,
                ScheduledSendStatus::Failed,
                Some("obsolete")
            )
            .is_err()
    );
    assert!(
        receiver
            .begin_claimed_scheduled_send_attempt(
                &owned,
                old_token,
                "<revoked@example.test>",
                None,
                None
            )
            .is_err()
    );
    assert!(
        !receiver
            .claimed_scheduled_attempt_can_send(owned.id, old_token)
            .unwrap()
    );
    assert!(
        reopened
            .begin_claimed_scheduled_send_attempt(
                &owned,
                new_token,
                "<current@example.test>",
                None,
                None
            )
            .unwrap()
            .is_none()
    );
    assert!(
        reopened
            .claimed_scheduled_attempt_can_send(owned.id, new_token)
            .unwrap()
    );
    assert!(
        !receiver
            .claim_due_scheduled_send_with_attempt(owned.id, 200, 220, Uuid::new_v4())
            .unwrap()
    );
}

#[test]
fn stale_owned_results_recover_from_the_exact_attempt_after_reopen() {
    for (attempt_result, expected, editable) in [
        ("accepted", ScheduledSendStatus::Sent, false),
        ("failed", ScheduledSendStatus::Failed, true),
        ("unknown", ScheduledSendStatus::NeedsVerification, false),
        ("registered", ScheduledSendStatus::NeedsVerification, false),
        ("deferred", ScheduledSendStatus::Pending, false),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("mailbox.sqlite");
        let writer = MailboxStore::open(&path).unwrap();
        let account = seed_account(&writer);
        let draft = seed_draft(&writer, &account);
        writer.set_message_body_ref(draft, "fixture-draft").unwrap();
        let task = scheduled_send(account.id, draft, 200);
        writer.insert_scheduled_send(&task).unwrap();
        let token = Uuid::new_v4();
        assert!(
            writer
                .claim_due_scheduled_send_with_attempt(task.id, 200, 220, token)
                .unwrap()
        );
        assert!(
            writer
                .begin_claimed_scheduled_send_attempt(
                    &task,
                    token,
                    "<fixture@example.test>",
                    None,
                    None
                )
                .unwrap()
                .is_none()
        );
        match attempt_result {
            "accepted" => writer
                .finish_compose_attempt(token, Some("<fixture@example.test>"), None)
                .unwrap(),
            "failed" => writer
                .finish_compose_attempt(token, None, Some(("SMTP_SEND_FAILED", false)))
                .unwrap(),
            "unknown" => writer
                .finish_compose_attempt(token, None, Some(("SMTP_SEND_UNKNOWN", true)))
                .unwrap(),
            "deferred" => writer
                .finish_compose_attempt(token, None, Some(("APP_LOCKED", false)))
                .unwrap(),
            _ => {}
        }
        let receiver = MailboxStore::open(&path).unwrap();
        drop(writer);
        receiver.fail_stale_scheduled_sends(0).unwrap();
        let reopened = MailboxStore::open(&path).unwrap();
        let recovered = reopened.scheduled_send(task.id).unwrap();
        assert_eq!(recovered.status, expected, "{attempt_result}");
        assert_eq!(
            recovered.remote_message_id.is_some(),
            attempt_result == "accepted"
        );
        assert_eq!(
            reopened.draft_owned_by_scheduled_send(draft).unwrap(),
            !editable
        );
        assert!(
            !reopened
                .claimed_scheduled_attempt_can_send(task.id, token)
                .unwrap()
        );
        let entries = reopened.compose_outbox_entries(account.id).unwrap();
        let row = entries
            .iter()
            .find(|entry| entry.id == task.id.to_string())
            .unwrap();
        assert_eq!(row.resumable_draft_id, editable.then_some(draft));
        if attempt_result == "registered" {
            assert!(
                entries
                    .iter()
                    .any(|entry| entry.id == token.to_string()
                        && entry.status == "needs_verification")
            );
        }
    }
}

#[test]
fn v50_sending_rows_and_ambiguous_legacy_failures_remain_protected() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("mailbox.sqlite");
    let original = MailboxStore::open(&path).unwrap();
    let account = seed_account(&original);
    let draft = seed_draft(&original, &account);
    let legacy = scheduled_send(account.id, draft, 200);
    original.insert_scheduled_send(&legacy).unwrap();
    assert!(original.claim_scheduled_send(legacy.id).unwrap());
    let mut legacy_draft = original.message_envelope(draft).unwrap();
    legacy_draft.id = Uuid::new_v4();
    original.insert_message_envelope(&legacy_draft).unwrap();
    original
        .set_message_body_ref(legacy_draft.id, "legacy-draft")
        .unwrap();
    let ambiguous = scheduled_send(account.id, legacy_draft.id, 190);
    original.insert_scheduled_send(&ambiguous).unwrap();
    assert!(original.claim_scheduled_send(ambiguous.id).unwrap());
    original
        .update_scheduled_send_status(
            ambiguous.id,
            ScheduledSendStatus::Failed,
            Some("stale claim reclaimed without remote message id"),
        )
        .unwrap();
    drop(original);
    super::legacy_search::rewrite(&path, 50);
    let sql = Connection::open(&path).unwrap();
    sql.execute_batch(
        "ALTER TABLE scheduled_sends DROP COLUMN claim_attempt_id;
        DROP INDEX idx_compose_send_attempts_draft_status;
        UPDATE scheduled_sends SET updated_at = datetime('now', '+1 hour');
        DELETE FROM schema_migrations;
        INSERT INTO schema_migrations(version) VALUES (50);",
    )
    .unwrap();
    drop(sql);
    let migrated = MailboxStore::open(&path).unwrap();
    assert_eq!(
        migrated.schema_version().unwrap(),
        mailbox_storage::SCHEMA_VERSION
    );
    let index_columns: String = Connection::open(&path).unwrap().query_row(
        "SELECT group_concat(name, ',') FROM pragma_index_info('idx_compose_send_attempts_draft_status')",
        [], |row| row.get(0),
    ).unwrap();
    assert_eq!(index_columns, "account_id,draft_message_id,status");
    migrated.fail_stale_scheduled_sends(0).unwrap();
    assert_eq!(
        migrated.scheduled_send(legacy.id).unwrap().status,
        ScheduledSendStatus::NeedsVerification
    );
    assert!(migrated.draft_owned_by_scheduled_send(draft).unwrap());
    assert!(
        migrated
            .draft_owned_by_scheduled_send(legacy_draft.id)
            .unwrap()
    );
    let rows = migrated.compose_outbox_entries(account.id).unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.into_iter().all(|row| row.resumable_draft_id.is_none()));
}

#[test]
fn outbox_schedule_entries_in_the_same_second_have_stable_order() {
    let store = MailboxStore::open(":memory:").unwrap();
    let account = seed_account(&store);
    let draft = seed_draft(&store, &account);
    let mut first = scheduled_send(account.id, draft, 200);
    let mut second = scheduled_send(account.id, draft, 200);
    first.id = Uuid::from_u128(1);
    second.id = Uuid::from_u128(2);
    store.insert_scheduled_send(&second).unwrap();
    store.insert_scheduled_send(&first).unwrap();
    let ids: Vec<_> = store
        .compose_outbox_entries(account.id)
        .unwrap()
        .into_iter()
        .map(|entry| entry.id)
        .collect();
    assert_eq!(ids, [first.id.to_string(), second.id.to_string()]);
}

#[test]
fn failed_schedule_entry_requires_draft_folder_and_body_ref() {
    let store = MailboxStore::open(":memory:").unwrap();
    let account = seed_account(&store);
    let draft = seed_draft(&store, &account);
    let folder = store.message_envelope(draft).unwrap().folder_id;
    let schedule = scheduled_send(account.id, draft, 100);
    store.insert_scheduled_send(&schedule).unwrap();
    assert!(store.claim_scheduled_send(schedule.id).unwrap());
    store
        .update_scheduled_send_status(
            schedule.id,
            ScheduledSendStatus::Failed,
            Some("preflight rejected: account is not active"),
        )
        .unwrap();
    let resumable = || store.compose_outbox_entries(account.id).unwrap()[0].resumable_draft_id;
    assert_eq!(resumable(), None);
    store.set_message_body_ref(draft, "fixture-draft").unwrap();
    assert_eq!(resumable(), Some(draft));
    store
        .set_folder_special_use(folder, Some(SpecialUse::Inbox))
        .unwrap();
    assert_eq!(resumable(), None);
}

#[test]
fn old_manual_resolution_cannot_publish_on_the_current_claim() {
    for accepted in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("mailbox.sqlite");
        let worker = MailboxStore::open(&path).unwrap();
        let account = seed_account(&worker);
        let draft = seed_draft(&worker, &account);
        let task = scheduled_send(account.id, draft, 200);
        worker.insert_scheduled_send(&task).unwrap();
        let old_attempt = Uuid::new_v4();
        worker
            .begin_recoverable_compose_attempt(
                old_attempt,
                account.id,
                Some(draft),
                "<old@example.test>",
                &format!("scheduled:{}", task.id),
                None,
                None,
                true,
            )
            .unwrap();
        worker
            .finish_compose_attempt(old_attempt, None, Some(("COMPOSE_INTERRUPTED", true)))
            .unwrap();
        let current = Uuid::new_v4();
        assert!(
            worker
                .claim_due_scheduled_send_with_attempt(task.id, 200, 220, current)
                .unwrap()
        );

        let ui = MailboxStore::open(&path).unwrap();
        ui.resolve_compose_attempt_manually(old_attempt, account.id, accepted)
            .unwrap();
        let schedule = worker.scheduled_send(task.id).unwrap();
        assert_eq!(schedule.status, ScheduledSendStatus::Sending);
        assert!(schedule.remote_message_id.is_none());
        assert!(schedule.last_error.is_none());
        assert!(
            worker
                .release_claimed_scheduled_send(task.id, current)
                .unwrap()
        );
    }
}

#[test]
fn independent_send_attempt_prevents_failed_schedule_from_being_reopened() {
    for outcome in ["sending", "unknown", "accepted", "failed"] {
        let store = MailboxStore::open(":memory:").unwrap();
        let account = seed_account(&store);
        let draft = seed_draft(&store, &account);
        let task = scheduled_send(account.id, draft, 200);
        store.set_message_body_ref(draft, "fixture-draft").unwrap();
        store.insert_scheduled_send(&task).unwrap();
        assert!(store.claim_scheduled_send(task.id).unwrap());
        store
            .update_scheduled_send_status(
                task.id,
                ScheduledSendStatus::Failed,
                Some("preflight rejected: account is not active"),
            )
            .unwrap();
        let resumable = || {
            store
                .compose_outbox_entries(account.id)
                .unwrap()
                .into_iter()
                .find(|entry| entry.id == task.id.to_string())
                .unwrap()
                .resumable_draft_id
        };
        assert_eq!(resumable(), Some(draft));
        let attempt = Uuid::new_v4();
        store
            .begin_compose_attempt(attempt, account.id, Some(draft), "<manual@example.test>")
            .unwrap();
        match outcome {
            "unknown" => store
                .finish_compose_attempt(attempt, None, Some(("COMPOSE_OUTCOME_UNKNOWN", true)))
                .unwrap(),
            "accepted" => store
                .finish_compose_attempt(attempt, Some("<manual@example.test>"), None)
                .unwrap(),
            "failed" => store
                .finish_compose_attempt(attempt, None, Some(("SMTP_SEND_FAILED", false)))
                .unwrap(),
            _ => {}
        }
        assert_eq!(
            resumable(),
            (outcome == "failed").then_some(draft),
            "{outcome}"
        );
        assert_eq!(
            store.draft_edit_is_blocked(draft).unwrap(),
            outcome != "failed"
        );
    }
}

#[test]
fn manual_resolution_accepts_owned_and_proven_legacy_links_only() {
    for (link, expected) in [
        ("owned", ScheduledSendStatus::Failed),
        ("exact", ScheduledSendStatus::Failed),
        ("unique", ScheduledSendStatus::Failed),
        ("unrelated", ScheduledSendStatus::NeedsVerification),
        ("ambiguous", ScheduledSendStatus::NeedsVerification),
    ] {
        let store = MailboxStore::open(":memory:").unwrap();
        let account = seed_account(&store);
        let draft = seed_draft(&store, &account);
        let task = scheduled_send(account.id, draft, 200);
        store.insert_scheduled_send(&task).unwrap();
        let attempt_id = Uuid::new_v4();
        let message_id = "<manual@example.test>";
        if link == "owned" {
            assert!(
                store
                    .claim_due_scheduled_send_with_attempt(task.id, 200, 220, attempt_id)
                    .unwrap()
            );
            store
                .begin_claimed_scheduled_send_attempt(&task, attempt_id, message_id, None, None)
                .unwrap();
        } else {
            assert!(store.claim_scheduled_send(task.id).unwrap());
            match link {
                "exact" | "unrelated" => {
                    let fingerprint = if link == "exact" {
                        format!("scheduled:{}", task.id)
                    } else {
                        "independent-send".to_owned()
                    };
                    store
                        .begin_recoverable_compose_attempt(
                            attempt_id,
                            account.id,
                            Some(draft),
                            message_id,
                            &fingerprint,
                            None,
                            None,
                            true,
                        )
                        .unwrap();
                }
                _ => store
                    .begin_compose_attempt(attempt_id, account.id, Some(draft), message_id)
                    .unwrap(),
            }
            if link == "ambiguous" {
                store
                    .insert_scheduled_send(&scheduled_send(account.id, draft, 300))
                    .unwrap();
            }
        }
        store
            .finish_compose_attempt(attempt_id, None, Some(("COMPOSE_INTERRUPTED", true)))
            .unwrap();
        store.fail_stale_scheduled_sends(0).unwrap();
        store
            .resolve_compose_attempt_manually(attempt_id, account.id, false)
            .unwrap();
        let resolved = store.scheduled_send(task.id).unwrap();
        assert_eq!(resolved.status, expected, "{link}");
        assert_eq!(
            resolved.last_error.as_deref(),
            Some(if expected == ScheduledSendStatus::Failed {
                "COMPOSE_MANUALLY_CONFIRMED_NOT_SENT"
            } else {
                "COMPOSE_INTERRUPTED"
            })
        );
    }
}

#[test]
fn concurrent_source_attempt_blocks_snapshot_and_schedule_commit() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("mailbox.sqlite");
    let store = MailboxStore::open(&path).unwrap();
    let account = seed_account(&store);
    let original = seed_draft(&store, &account);
    let mut message = store.message_envelope(original).unwrap();
    message.id = Uuid::new_v4();
    let task = scheduled_send(account.id, message.id, 200);
    let document = mailbox_storage::SearchDocument {
        message_id: message.id,
        sender: &account.email,
        recipients: "",
        subject: "Send schedule",
        body: "fixture",
        attachment_name: "",
    };
    let commit = || {
        store.commit_compose_snapshot(
            &message,
            None,
            "fresh-blob",
            &[],
            &document,
            None,
            Some(&task),
            Some(original),
        )
    };
    assert!(!store.draft_edit_is_blocked(original).unwrap());

    let other = MailboxStore::open(&path).unwrap();
    let competing = Uuid::new_v4();
    other
        .begin_compose_attempt(
            competing,
            account.id,
            Some(original),
            "<competing@example.test>",
        )
        .unwrap();
    assert!(
        commit()
            .unwrap_err()
            .to_string()
            .contains("COMPOSE_DRAFT_UNAVAILABLE")
    );
    assert!(store.message_envelope(message.id).is_err());
    assert!(store.scheduled_send(task.id).is_err());

    other
        .finish_compose_attempt(competing, None, Some(("SMTP_SEND_FAILED", false)))
        .unwrap();
    commit().unwrap();
    assert_eq!(
        store.scheduled_send(task.id).unwrap().draft_message_id,
        message.id
    );
}
