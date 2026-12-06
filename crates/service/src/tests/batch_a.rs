use super::*;

#[test]
fn imap_archive_batch_stays_local_and_preserves_existing_pending_intents() {
    let store = MailboxStore::open(":memory:").unwrap();
    let account = account_for_test("archive-batch@example.test");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let destination = folder_for_test(account.id, "Archive", SpecialUse::Archive);
    let detached = message_for_test(account.id, inbox.id, "detached");
    let remote = message_for_test(account.id, inbox.id, "current remote");
    store.insert_account(&account).unwrap();
    store.insert_folder(&inbox).unwrap();
    store.insert_folder(&destination).unwrap();
    store.insert_message_envelope(&detached).unwrap();
    store.insert_message_envelope(&remote).unwrap();
    map_current_imap_messages_for_test(&store, &inbox, &[(remote.id, 4)]);
    let run = |ids: &[Uuid], action| {
        execute_message_batch(
            &store,
            &AppConfig::default(),
            MessageBatchRequestDto {
                message_ids: ids.iter().map(Uuid::to_string).collect(),
                action,
                batch_limit: None,
            },
        )
        .unwrap()
    };
    let both = run(&[detached.id, remote.id], MessageBatchActionDto::MarkRead);
    assert_eq!(both.success_count, 2);
    assert_eq!(both.queued_sync_operation_ids.len(), 1);
    assert!(store.message_envelope(detached.id).unwrap().seen);
    assert!(store.message_envelope(remote.id).unwrap().seen);
    let pending = store.list_pending_outbox_operations(10).unwrap();
    assert!(pending[0].payload_json.contains(&remote.id.to_string()));
    let action = run(
        &[detached.id],
        MessageBatchActionDto::Move {
            target_folder_id: destination.id.to_string(),
        },
    );
    assert_eq!(action.success_count, 1);
    assert!(action.queued_sync_operation_ids.is_empty());
    assert_eq!(
        store.message_envelope(detached.id).unwrap().folder_id,
        destination.id
    );
    assert_eq!(store.list_pending_outbox_operations(10).unwrap(), pending);
}

#[test]
fn message_batch_marks_reads_moves_and_marks_junk() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("sender@example.com");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let archive = folder_for_test(account.id, "Archive", SpecialUse::Archive);
    let junk = folder_for_test(account.id, "Junk", SpecialUse::Junk);
    let first = message_for_test(account.id, inbox.id, "first");
    let second = message_for_test(account.id, inbox.id, "second");
    let third = message_for_test(account.id, inbox.id, "third");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store.insert_folder(&archive).expect("archive inserts");
    store.insert_folder(&junk).expect("junk inserts");
    store
        .insert_message_envelopes(&[first.clone(), second.clone(), third.clone()])
        .expect("messages insert");
    map_current_imap_messages_for_test(
        &store,
        &inbox,
        &[(first.id, 1), (second.id, 2), (third.id, 3)],
    );

    let read_result = execute_message_batch(
        &store,
        &AppConfig::default(),
        MessageBatchRequestDto {
            message_ids: vec![first.id.to_string(), second.id.to_string()],
            action: MessageBatchActionDto::MarkRead,
            batch_limit: Some(1),
        },
    )
    .expect("batch read succeeds");
    assert_eq!(read_result.success_count, 2);
    assert_eq!(read_result.queued_sync_operation_ids.len(), 2);
    assert!(store.message_envelope(first.id).expect("first reads").seen);

    let move_result = execute_message_batch(
        &store,
        &AppConfig::default(),
        MessageBatchRequestDto {
            message_ids: vec![first.id.to_string()],
            action: MessageBatchActionDto::Move {
                target_folder_id: archive.id.to_string(),
            },
            batch_limit: None,
        },
    )
    .expect("batch move succeeds");
    assert_eq!(move_result.success_count, 1);
    assert_eq!(
        store
            .message_envelope(first.id)
            .expect("moved message reads")
            .folder_id,
        archive.id
    );

    let junk_result = execute_message_batch(
        &store,
        &AppConfig::default(),
        MessageBatchRequestDto {
            message_ids: vec![third.id.to_string()],
            action: MessageBatchActionDto::MarkJunk,
            batch_limit: None,
        },
    )
    .expect("batch junk succeeds");
    assert_eq!(junk_result.success_count, 1);
    assert_eq!(junk_result.queued_sync_operation_ids.len(), 2);
    assert_eq!(
        store
            .message_envelope(third.id)
            .expect("junk message reads")
            .folder_id,
        junk.id
    );
    assert_eq!(
        store.message_labels(third.id).expect("labels read"),
        vec!["junk"]
    );
}

#[test]
fn message_batch_respects_configured_read_only_policy() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("readonly@example.com");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let junk = folder_for_test(account.id, "Junk", SpecialUse::Junk);
    let message = message_for_test(account.id, inbox.id, "corp");
    let message2 = message_for_test(account.id, inbox.id, "corp-del");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store.insert_folder(&junk).expect("junk inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    store
        .insert_message_envelope(&message2)
        .expect("message2 inserts");

    let mut config = AppConfig::default();
    config.account_policies.insert(
        account.email.clone(),
        mailbox_core::AccountPolicy {
            read_only: true,
            allow_self_send_tests: true,
            allow_read_tests: true,
            allow_automated_tests: true,
            allow_write_tests: false,
            temporary: false,
            skip_credentials: false,
            note: Some("test read-only".to_owned()),
        },
    );

    // 已读：本地成功，不入 outbox
    let read_result = execute_message_batch(
        &store,
        &config,
        MessageBatchRequestDto {
            message_ids: vec![message.id.to_string()],
            action: MessageBatchActionDto::MarkRead,
            batch_limit: None,
        },
    )
    .expect("mark read ok");
    assert_eq!(read_result.success_count, 1);
    assert!(read_result.queued_sync_operation_ids.is_empty());

    let del_result = execute_message_batch(
        &store,
        &config,
        MessageBatchRequestDto {
            message_ids: vec![message2.id.to_string()],
            action: MessageBatchActionDto::Delete,
            batch_limit: None,
        },
    )
    .expect("batch returns");
    assert_eq!(del_result.success_count, 0);
    assert_eq!(del_result.failure_count, 1);
    assert!(del_result.failures[0].error.contains("read-only"));
    assert!(store.message_envelope(message2.id).is_ok());

    // 移动：只读策略拦截
    let move_result = execute_message_batch(
        &store,
        &config,
        MessageBatchRequestDto {
            message_ids: vec![message.id.to_string()],
            action: MessageBatchActionDto::Move {
                target_folder_id: junk.id.to_string(),
            },
            batch_limit: None,
        },
    )
    .expect("batch returns");
    assert_eq!(move_result.success_count, 0);
    assert_eq!(move_result.failure_count, 1);
    assert!(move_result.failures[0].error.contains("read-only"));
}

#[test]
fn message_batch_without_policy_allows_server_write_queue() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("normal@example.com");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let message = message_for_test(account.id, inbox.id, "n1");
    store.insert_account(&account).expect("account");
    store.insert_folder(&inbox).expect("inbox");
    store.insert_message_envelope(&message).expect("msg");
    map_current_imap_messages_for_test(&store, &inbox, &[(message.id, 1)]);

    let result = execute_message_batch(
        &store,
        &AppConfig::default(),
        MessageBatchRequestDto {
            message_ids: vec![message.id.to_string()],
            action: MessageBatchActionDto::MarkRead,
            batch_limit: None,
        },
    )
    .expect("ok");
    assert_eq!(result.success_count, 1);
    assert_eq!(result.queued_sync_operation_ids.len(), 1);
}

#[test]
fn message_recall_reports_unsupported_for_sent_message_without_provider() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("sender@example.com");
    let sent = folder_for_test(account.id, "Sent", SpecialUse::Sent);
    let message = message_for_test(account.id, sent.id, "sent");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&sent).expect("sent inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");

    let capability = message_recall_capability_for_store(
        &store,
        &AppConfig::default(),
        MessageRecallRequestDto {
            message_id: message.id.to_string(),
            sent_at_epoch_secs: Some(100),
            now_epoch_secs: Some(120),
            recall_window_secs: Some(300),
        },
    )
    .expect("capability returns");

    assert!(!capability.supported);
    assert!(!capability.can_request);
    assert_eq!(capability.provider.as_deref(), Some("example.com"));

    let result = execute_message_recall(
        &store,
        &AppConfig::default(),
        MessageRecallRequestDto {
            message_id: message.id.to_string(),
            sent_at_epoch_secs: Some(100),
            now_epoch_secs: Some(120),
            recall_window_secs: Some(300),
        },
    )
    .expect("recall returns structured status");
    assert_eq!(result.status, "unsupported");
}

#[test]
fn message_recall_reports_expired_before_provider_check() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("sender@example.com");
    let sent = folder_for_test(account.id, "Sent", SpecialUse::Sent);
    let message = message_for_test(account.id, sent.id, "sent");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&sent).expect("sent inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");

    let result = execute_message_recall(
        &store,
        &AppConfig::default(),
        MessageRecallRequestDto {
            message_id: message.id.to_string(),
            sent_at_epoch_secs: Some(100),
            now_epoch_secs: Some(500),
            recall_window_secs: Some(60),
        },
    )
    .expect("recall returns structured status");

    assert_eq!(result.status, "expired");
}

#[test]
fn message_recall_blocks_when_account_policy_is_read_only() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("readonly@example.com");
    let sent = folder_for_test(account.id, "Sent", SpecialUse::Sent);
    let message = message_for_test(account.id, sent.id, "corp sent");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&sent).expect("sent inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");

    let mut config = AppConfig::default();
    config.account_policies.insert(
        account.email.clone(),
        mailbox_core::AccountPolicy {
            read_only: true,
            allow_self_send_tests: false,
            allow_read_tests: true,
            allow_automated_tests: false,
            allow_write_tests: false,
            temporary: false,
            skip_credentials: false,
            note: None,
        },
    );

    let result = execute_message_recall(
        &store,
        &config,
        MessageRecallRequestDto {
            message_id: message.id.to_string(),
            sent_at_epoch_secs: None,
            now_epoch_secs: None,
            recall_window_secs: None,
        },
    )
    .expect("recall returns structured status");

    assert_eq!(result.status, "blocked");
}
