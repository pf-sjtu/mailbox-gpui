use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

struct UncertainWriteExecutor {
    calls: AtomicUsize,
    retryable: bool,
}

#[test]
fn definite_imap_rejection_retains_normal_retry_policy() {
    let store = MailboxStore::open(":memory:").unwrap();
    let account = crate::tests::account_for_test("synthetic@example.com");
    store.insert_account(&account).unwrap();
    let operation = OutboxOperation {
        id: Uuid::new_v4(),
        account_id: account.id,
        kind: OutboxOperationKind::Copy,
        payload_json: "{}".to_owned(),
        status: OutboxOperationStatus::Pending,
        retry_count: 0,
        last_error_json: None,
    };
    store.enqueue_outbox_operation(&operation).unwrap();
    store
        .claim_due_outbox_operation(operation.id, "synthetic", current_outbox_epoch_secs())
        .unwrap();
    assert!(
        record_outbox_failure(
            &store,
            operation.id,
            &AppError::Network {
                code: "IMAP_COMMAND_FAILED".to_owned(),
                message: "NO unavailable".to_owned(),
                retryable: true,
            }
        )
        .unwrap()
    );
    assert!(
        store
            .list_outbox_operations_requiring_verification(10)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store
            .list_due_outbox_operations(current_outbox_epoch_secs() + 3600, 10)
            .unwrap()[0]
            .id,
        operation.id
    );
}

#[async_trait]
impl OutboxReplayExecutor for UncertainWriteExecutor {
    async fn replay_outbox_operation(&self, _: &OutboxOperation) -> AppResult<()> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Err(AppError::Network {
            code: "IMAP_WRITE_OUTCOME_UNKNOWN".to_owned(),
            message: "synthetic completion lost".to_owned(),
            retryable: self.retryable,
        })
    }
}

#[tokio::test]
async fn imap_unknown_write_is_persistently_isolated_before_second_replay() {
    for retryable in [false, true] {
        let store = Arc::new(Mutex::new(MailboxStore::open(":memory:").unwrap()));
        let account = crate::tests::account_for_test("synthetic@example.com");
        let operation = OutboxOperation {
            id: Uuid::new_v4(),
            account_id: account.id,
            kind: OutboxOperationKind::Copy,
            payload_json: "{}".to_owned(),
            status: OutboxOperationStatus::Pending,
            retry_count: 0,
            last_error_json: None,
        };
        {
            let db = store.lock().unwrap();
            db.insert_account(&account).unwrap();
            db.enqueue_outbox_operation(&operation).unwrap();
        }
        let executor = UncertainWriteExecutor {
            calls: AtomicUsize::new(0),
            retryable,
        };
        replay_pending_outbox_unlocked(&store, &executor, OutboxReplayPolicy::default())
            .await
            .unwrap();
        replay_pending_outbox_unlocked(&store, &executor, OutboxReplayPolicy::default())
            .await
            .unwrap();
        assert_eq!(executor.calls.load(Ordering::SeqCst), 1);
        let db = store.lock().unwrap();
        let held = db
            .list_outbox_operations_requiring_verification(10)
            .unwrap();
        assert_eq!(
            held.iter().map(|op| op.id).collect::<Vec<_>>(),
            vec![operation.id],
            "unknown command completion must enter the existing remote-verification queue"
        );
        assert!(
            db.list_due_outbox_operations(current_outbox_epoch_secs() + 3600, 10)
                .unwrap()
                .is_empty()
        );
    }
}

#[test]
fn message_move_rejection_restores_source_success_stays_and_unknown_is_held() {
    use crate::tests::{account_for_test, folder_for_test, message_for_test};
    use mailbox_core::SpecialUse;
    let store = MailboxStore::open(":memory:").unwrap();
    let account = account_for_test("fixture@example.invalid");
    store.insert_account(&account).unwrap();
    let source = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let target = folder_for_test(account.id, "Archive", SpecialUse::Archive);
    store.insert_folder(&source).unwrap();
    store.insert_folder(&target).unwrap();
    store
        .upsert_imap_folder_state(
            account.id,
            &mailbox_core::ImapFolderState {
                folder_id: source.id,
                uid_validity: Some(41),
                uid_next: Some(4),
                highest_modseq: None,
                cursor_json: "{}".to_owned(),
                error_json: None,
            },
        )
        .unwrap();

    for (uid, subject, expected, error) in [
        (
            1,
            "rejected",
            source.id,
            Some(AppError::validation(
                "IMAP_MOVE_REJECTED",
                "NO permission denied",
            )),
        ),
        (2, "success", target.id, None),
        (
            3,
            "unknown",
            target.id,
            Some(mailbox_backends::imap::imap_write_outcome_unknown(
                "UID MOVE",
            )),
        ),
    ] {
        let message = message_for_test(account.id, source.id, subject);
        store.insert_message_envelope(&message).unwrap();
        store
            .upsert_imap_message_uid(&mailbox_core::ImapMessageUid {
                account_id: account.id,
                folder_id: source.id,
                message_id: message.id,
                uid_validity: 41,
                uid,
            })
            .unwrap();
        let result = crate::message::execute_message_batch(
            &store,
            &AppConfig::default(),
            crate::dtos::MessageBatchRequestDto {
                message_ids: vec![message.id.to_string()],
                action: crate::dtos::MessageBatchActionDto::Move {
                    target_folder_id: target.id.to_string(),
                },
                batch_limit: None,
            },
        )
        .unwrap();
        assert_eq!(result.success_count, 1, "{:?}", result.failures);
        assert_eq!(result.queued_sync_operation_ids.len(), 1, "{subject}");
        let id = Uuid::parse_str(&result.queued_sync_operation_ids[0]).unwrap();
        assert_eq!(
            store.message_envelope(message.id).unwrap().folder_id,
            target.id
        );
        assert!(
            store
                .claim_due_outbox_operation(id, "fixture", current_outbox_epoch_secs())
                .unwrap()
        );
        if let Some(error) = error {
            assert!(!record_outbox_failure(&store, id, &error).unwrap());
        } else {
            store.mark_outbox_operation_succeeded(id).unwrap();
        }
        assert_eq!(
            store.message_envelope(message.id).unwrap().folder_id,
            expected,
            "{subject}"
        );
        let held = store
            .list_outbox_operations_requiring_verification(10)
            .unwrap();
        assert_eq!(
            held.iter().any(|entry| entry.id == id),
            subject == "unknown"
        );
    }
}

#[test]
fn consecutive_moves_of_the_same_message_preserve_success_or_restore_the_original_folder() {
    use crate::tests::{account_for_test, custom_folder_for_test, message_for_test};
    for second_succeeds in [true, false] {
        let store = MailboxStore::open(":memory:").unwrap();
        let owner = account_for_test("consecutive@example.invalid");
        store.insert_account(&owner).unwrap();
        let [source, first, second] = ["Inbox", "Projects", "Archive"].map(|name| {
            let folder = custom_folder_for_test(owner.id, name);
            store.insert_folder(&folder).unwrap();
            folder.id
        });
        let message = message_for_test(owner.id, source, "Two consecutive moves");
        store.insert_message_envelope(&message).unwrap();
        store
            .upsert_imap_folder_state(
                owner.id,
                &mailbox_core::ImapFolderState {
                    folder_id: source,
                    uid_validity: Some(41),
                    uid_next: Some(2),
                    highest_modseq: None,
                    cursor_json: "{}".to_owned(),
                    error_json: None,
                },
            )
            .unwrap();
        store
            .upsert_imap_message_uid(&mailbox_core::ImapMessageUid {
                account_id: owner.id,
                folder_id: source,
                message_id: message.id,
                uid_validity: 41,
                uid: 1,
            })
            .unwrap();
        let move_ids = [first, second].map(|target| {
            let result = crate::message::execute_message_batch(
                &store,
                &AppConfig::default(),
                crate::dtos::MessageBatchRequestDto {
                    message_ids: vec![message.id.to_string()],
                    action: crate::dtos::MessageBatchActionDto::Move {
                        target_folder_id: target.to_string(),
                    },
                    batch_limit: None,
                },
            )
            .unwrap();
            assert_eq!(result.success_count, 1, "{:?}", result.failures);
            result.queued_moves[&message.id.to_string()]
        });
        let reject = |id| {
            assert!(
                !record_outbox_failure(
                    &store,
                    id,
                    &AppError::validation("IMAP_MOVE_REJECTED", "permission denied")
                )
                .unwrap()
            );
        };
        let claim = |id| {
            assert!(
                store
                    .claim_due_outbox_operation(id, "fixture", i64::MAX)
                    .unwrap()
            );
        };
        claim(move_ids[0]);
        reject(move_ids[0]);
        assert_eq!(
            store.message_envelope(message.id).unwrap().folder_id,
            second
        );
        claim(move_ids[1]);
        if second_succeeds {
            store.mark_outbox_operation_succeeded(move_ids[1]).unwrap();
        } else {
            reject(move_ids[1]);
        }
        assert_eq!(
            store.message_envelope(message.id).unwrap().folder_id,
            if second_succeeds { second } else { source }
        );
    }
}
