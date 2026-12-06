//! 邮件整理边界：废纸篓内删除即永久删除、同夹移动为空操作。
use super::*;

fn seed_with_trash(store: &MailboxStore) -> (Account, Folder, Folder, MessageEnvelope) {
    let account = account_for_test("edge@example.com");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let trash = folder_for_test(account.id, "Trash", SpecialUse::Trash);
    let message = message_for_test(account.id, trash.id, "in-trash");
    store.insert_account(&account).expect("account");
    store.insert_folder(&inbox).expect("inbox");
    store.insert_folder(&trash).expect("trash");
    store.insert_message_envelope(&message).expect("message");
    (account, inbox, trash, message)
}

fn pending_kinds(store: &MailboxStore) -> Vec<OutboxOperationKind> {
    store
        .list_pending_outbox_operations(100)
        .expect("pending")
        .into_iter()
        .map(|operation| operation.kind)
        .collect()
}

#[test]
fn delete_inside_trash_is_permanent_and_queues_only_remote_delete() {
    let store = MailboxStore::open(":memory:").expect("store");
    let (_account, _inbox, trash, message) = seed_with_trash(&store);
    map_current_imap_messages_for_test(&store, &trash, &[(message.id, 42)]);

    let result = execute_message_batch(
        &store,
        &AppConfig::default(),
        MessageBatchRequestDto {
            message_ids: vec![message.id.to_string()],
            action: MessageBatchActionDto::Delete,
            batch_limit: None,
        },
    )
    .expect("batch delete");

    assert_eq!(result.success_count, 1);
    assert!(store.message_envelope(message.id).is_err(), "row is gone");
    assert_eq!(pending_kinds(&store), vec![OutboxOperationKind::Delete]);
}

#[test]
fn delete_outside_trash_still_moves_to_trash() {
    let store = MailboxStore::open(":memory:").expect("store");
    let (account, inbox, trash, _) = seed_with_trash(&store);
    let message = message_for_test(account.id, inbox.id, "in-inbox");
    store.insert_message_envelope(&message).expect("message");
    map_current_imap_messages_for_test(&store, &inbox, &[(message.id, 42)]);

    execute_message_batch(
        &store,
        &AppConfig::default(),
        MessageBatchRequestDto {
            message_ids: vec![message.id.to_string()],
            action: MessageBatchActionDto::Delete,
            batch_limit: None,
        },
    )
    .expect("batch delete");

    assert_eq!(
        store.message_envelope(message.id).expect("moved").folder_id,
        trash.id
    );
    assert_eq!(pending_kinds(&store), vec![OutboxOperationKind::Move]);
}

#[test]
fn moving_to_current_folder_is_a_noop_without_outbox() {
    let store = MailboxStore::open(":memory:").expect("store");
    let (_account, _inbox, trash, message) = seed_with_trash(&store);

    let single = execute_message_move(&store, &AppConfig::default(), message.id, trash.id)
        .expect("single move");
    assert_eq!(single.queued_sync_operation_id, None);

    let batch = execute_message_batch(
        &store,
        &AppConfig::default(),
        MessageBatchRequestDto {
            message_ids: vec![message.id.to_string()],
            action: MessageBatchActionDto::Move {
                target_folder_id: trash.id.to_string(),
            },
            batch_limit: None,
        },
    )
    .expect("batch move");
    assert_eq!(batch.success_count, 1);
    assert!(batch.queued_sync_operation_ids.is_empty());
    assert!(pending_kinds(&store).is_empty());
    assert_eq!(
        store
            .message_envelope(message.id)
            .expect("still there")
            .folder_id,
        trash.id
    );
}

#[test]
fn same_folder_move_is_still_rejected_for_read_only_accounts() {
    let store = MailboxStore::open(":memory:").expect("store");
    let (account, _inbox, trash, message) = seed_with_trash(&store);
    let config = read_only_policy_config(&account.email);

    let error =
        execute_message_move(&store, &config, message.id, trash.id).expect_err("read-only rejects");
    assert!(!error.is_empty());
}
