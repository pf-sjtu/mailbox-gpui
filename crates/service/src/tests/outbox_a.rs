use super::*;

#[test]
fn imap_archive_reader_flags_stay_local_until_a_current_mapping_exists() {
    let store = MailboxStore::open(":memory:").unwrap();
    let account = account_for_test("archive-read@example.test");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let message = message_for_test(account.id, inbox.id, "detached archive");
    store.insert_account(&account).unwrap();
    store.insert_folder(&inbox).unwrap();
    store.insert_message_envelope(&message).unwrap();

    let update = |seen| {
        crate::message::update_flags_and_enqueue(
            &store,
            &AppConfig::default(),
            message.id,
            Some(seen),
            None,
            None,
            None,
        )
        .unwrap()
    };
    assert!(update(true).queued_sync_operation_id.is_none());
    assert!(store.message_envelope(message.id).unwrap().seen);
    assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());

    store
        .upsert_imap_folder_state(
            account.id,
            &mailbox_core::ImapFolderState {
                folder_id: inbox.id,
                uid_validity: Some(91),
                uid_next: Some(4),
                highest_modseq: None,
                cursor_json: "{}".into(),
                error_json: None,
            },
        )
        .unwrap();
    store
        .upsert_imap_message_uid(&mailbox_core::ImapMessageUid {
            account_id: account.id,
            folder_id: inbox.id,
            message_id: message.id,
            uid_validity: 91,
            uid: 3,
        })
        .unwrap();
    assert!(update(false).queued_sync_operation_id.is_some());
    assert!(!store.message_envelope(message.id).unwrap().seen);
}

#[test]
fn message_copy_read_only_blocks_without_local_or_outbox_change() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("readonly@example.com");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let archive = folder_for_test(account.id, "Archive", SpecialUse::Archive);
    let message = message_for_test(account.id, inbox.id, "copy");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store.insert_folder(&archive).expect("archive inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    let config = read_only_policy_config(&account.email);

    let error = execute_message_copy(&store, &config, message.id, archive.id)
        .expect_err("read-only copy must fail");
    assert!(error.contains("read-only"), "{error}");
    assert_eq!(
        store
            .list_message_envelopes_by_folder(archive.id, 10, 0)
            .expect("archive reads")
            .len(),
        0
    );
    assert!(
        store
            .list_pending_outbox_operations(10)
            .expect("pending lists")
            .is_empty()
    );
}

#[test]
fn message_copy_without_imap_uid_stays_local() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("imap@example.com");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let archive = folder_for_test(account.id, "Archive", SpecialUse::Archive);
    let message = message_for_test(account.id, inbox.id, "copy");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store.insert_folder(&archive).expect("archive inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");

    let result = execute_message_copy(&store, &AppConfig::default(), message.id, archive.id)
        .expect("local copy without uid");
    assert!(result.queued_sync_operation_id.is_none());
    assert_eq!(
        store
            .list_message_envelopes_by_folder(archive.id, 10, 0)
            .expect("archive reads")
            .len(),
        1
    );
    assert!(
        store
            .list_pending_outbox_operations(10)
            .expect("pending lists")
            .is_empty()
    );
}

#[test]
fn message_copy_imap_with_uid_enqueues_outbox() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("imap@example.com");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let archive = folder_for_test(account.id, "Archive", SpecialUse::Archive);
    let message = message_for_test(account.id, inbox.id, "copy");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store.insert_folder(&archive).expect("archive inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    map_current_imap_messages_for_test(&store, &inbox, &[(message.id, 42)]);

    let result = execute_message_copy(&store, &AppConfig::default(), message.id, archive.id)
        .expect("imap copy queues");
    assert!(result.queued_sync_operation_id.is_some());
    let pending = store
        .list_pending_outbox_operations(10)
        .expect("pending lists");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].kind, OutboxOperationKind::Copy);
    assert!(pending[0].payload_json.contains("source_message_id"));
    assert!(pending[0].payload_json.contains("new_message_id"));
}

#[test]
fn purge_aged_junk_enqueues_imap_delete_then_removes_local() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store opens");
    let account = account_for_test("imap@example.com");
    let junk = folder_for_test(account.id, "Junk", SpecialUse::Junk);
    let message = message_for_test(account.id, junk.id, "old spam");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&junk).expect("junk inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    store
        .upsert_imap_message_uid(&mailbox_core::ImapMessageUid {
            account_id: account.id,
            folder_id: junk.id,
            message_id: message.id,
            uid_validity: 1,
            uid: 99,
        })
        .expect("uid mapping");
    store
        .set_message_created_at(message.id, "2000-01-01 00:00:00")
        .expect("backdate");

    let deleted = purge_aged_special_use_messages(
        &store,
        &paths,
        &account,
        &AppConfig::default(),
        "junk",
        30,
    )
    .expect("purge");
    assert_eq!(deleted, 1);
    assert!(store.message_envelope(message.id).is_err());
    let pending = store
        .list_pending_outbox_operations(10)
        .expect("pending lists");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].kind, OutboxOperationKind::Delete);
    assert!(pending[0].payload_json.contains("\"uid\":99"));
    assert!(pending[0].payload_json.contains("Junk"));
}

#[test]
fn purge_aged_junk_skips_read_only_imap() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store opens");
    let account = account_for_test("readonly@example.com");
    let junk = folder_for_test(account.id, "Junk", SpecialUse::Junk);
    let message = message_for_test(account.id, junk.id, "old spam");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&junk).expect("junk inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    store
        .set_message_created_at(message.id, "2000-01-01 00:00:00")
        .expect("backdate");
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

    let deleted = purge_aged_special_use_messages(&store, &paths, &account, &config, "junk", 30)
        .expect("purge skipped");
    assert_eq!(deleted, 0);
    assert!(store.message_envelope(message.id).is_ok());
    assert!(
        store
            .list_pending_outbox_operations(10)
            .expect("pending")
            .is_empty()
    );
}

#[test]
fn purge_aged_junk_skips_unmapped_imap_so_server_copy_can_be_deleted_later() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store opens");
    let account = account_for_test("imap@example.com");
    let junk = folder_for_test(account.id, "Junk", SpecialUse::Junk);
    let message = message_for_test(account.id, junk.id, "old spam");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&junk).expect("junk inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    store
        .set_message_created_at(message.id, "2000-01-01 00:00:00")
        .expect("backdate");

    let deleted = purge_aged_special_use_messages(
        &store,
        &paths,
        &account,
        &AppConfig::default(),
        "junk",
        30,
    )
    .expect("purge skipped");
    assert_eq!(deleted, 0);
    assert!(store.message_envelope(message.id).is_ok());
    assert!(
        store
            .list_pending_outbox_operations(10)
            .expect("pending")
            .is_empty()
    );
}

#[test]
fn message_batch_hard_delete_without_trash_enqueues_imap_delete() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("imap@example.com");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let message = message_for_test(account.id, inbox.id, "gone");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    map_current_imap_messages_for_test(&store, &inbox, &[(message.id, 7)]);

    let result = execute_message_batch(
        &store,
        &AppConfig::default(),
        MessageBatchRequestDto {
            message_ids: vec![message.id.to_string()],
            action: MessageBatchActionDto::Delete,
            batch_limit: None,
        },
    )
    .expect("hard delete");
    assert_eq!(result.success_count, 1);
    assert_eq!(result.queued_sync_operation_ids.len(), 1);
    assert!(store.message_envelope(message.id).is_err());
    let pending = store
        .list_pending_outbox_operations(10)
        .expect("pending lists");
    assert_eq!(pending[0].kind, OutboxOperationKind::Delete);
    assert!(pending[0].payload_json.contains("\"uid\":7"));
}
