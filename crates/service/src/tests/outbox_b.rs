use super::*;

#[test]
fn message_copy_exchange_with_item_id_enqueues_outbox() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let mut account = account_for_test("exchange@example.com");
    account.protocol = ProtocolKind::Exchange;
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let archive = folder_for_test(account.id, "Archive", SpecialUse::Archive);
    let item_id = "AAMk.item";
    let message = MailboxStore::initial_ews_message_id(account.id, item_id);
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store.insert_folder(&archive).expect("archive inserts");
    crate::ews_sync::upsert_ews_item_with_delivery(
        &store,
        account.id,
        inbox.id,
        &crate::ews_sync::EwsItem {
            item_id: item_id.to_owned(),
            from: "sender@example.com".to_owned(),
            subject: "copy".to_owned(),
            ..crate::ews_sync::EwsItem::default()
        },
        false,
    )
    .expect("sync inserts EWS item");
    store
        .set_message_body_ref(message, "messages/body.eml")
        .expect("reader caches body");

    let result = execute_message_copy(&store, &AppConfig::default(), message, archive.id)
        .expect("exchange copy queues");
    assert!(result.queued_sync_operation_id.is_some());
    assert_eq!(
        crate::message::remote_delete_payload(&store, message).unwrap()["ews_item_id"],
        item_id
    );
    let copy_id = Uuid::parse_str(&result.message_id).expect("copy id");
    assert!(crate::message::remote_delete_payload(&store, copy_id).is_none());
    assert_eq!(
        store
            .list_pending_outbox_operations(10)
            .expect("pending lists")
            .len(),
        1
    );
}

#[test]
fn message_mark_not_junk_imap_enqueues_flags_then_move() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("imap@example.com");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let junk = folder_for_test(account.id, "Junk", SpecialUse::Junk);
    let message = message_for_test(account.id, junk.id, "not-junk");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store.insert_folder(&junk).expect("junk inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    store
        .replace_message_labels(message.id, &["junk".to_owned()])
        .expect("junk label");
    map_current_imap_messages_for_test(&store, &junk, &[(message.id, 1)]);

    let result =
        execute_message_mark_not_junk(&store, &AppConfig::default(), message.id, inbox.id, true)
            .expect("not junk queues");
    assert!(result.queued_sync_operation_id.is_some());
    assert_eq!(
        store
            .message_envelope(message.id)
            .expect("message reads")
            .folder_id,
        inbox.id
    );
    assert!(store.message_labels(message.id).expect("labels").is_empty());
    let pending = store
        .list_pending_outbox_operations(10)
        .expect("pending lists");
    assert_eq!(pending.len(), 2);
    assert_eq!(pending[0].kind, OutboxOperationKind::SetFlags);
    assert!(pending[0].payload_json.contains("$NotJunk"));
    assert_eq!(pending[1].kind, OutboxOperationKind::Move);
    assert!(pending[1].payload_json.contains(&inbox.id.to_string()));
    let filters = store.list_sender_filters(account.id).expect("filters");
    assert!(
        filters
            .iter()
            .any(|filter| filter.pattern.contains("alice"))
    );
}

#[test]
fn message_mark_not_junk_imap_archive_stays_local() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("archive@example.test");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let junk = folder_for_test(account.id, "Junk", SpecialUse::Junk);
    let message = message_for_test(account.id, junk.id, "local archive");
    store.insert_account(&account).unwrap();
    store.insert_folder(&inbox).unwrap();
    store.insert_folder(&junk).unwrap();
    store.insert_message_envelope(&message).unwrap();
    store
        .replace_message_labels(message.id, &["junk".to_owned()])
        .unwrap();

    let result =
        execute_message_mark_not_junk(&store, &AppConfig::default(), message.id, inbox.id, false)
            .unwrap();

    assert_eq!(
        store.message_envelope(message.id).unwrap().folder_id,
        inbox.id
    );
    assert!(store.message_labels(message.id).unwrap().is_empty());
    assert!(result.queued_sync_operation_id.is_none());
    assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());
}

#[test]
fn message_mark_not_junk_exchange_enqueues_move_only() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let mut account = account_for_test("exchange@example.com");
    account.protocol = ProtocolKind::Exchange;
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let junk = folder_for_test(account.id, "Junk", SpecialUse::Junk);
    let message = message_for_test(account.id, junk.id, "not-junk");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store.insert_folder(&junk).expect("junk inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");

    let result =
        execute_message_mark_not_junk(&store, &AppConfig::default(), message.id, inbox.id, false)
            .expect("exchange not junk queues");
    assert!(result.queued_sync_operation_id.is_some());
    let pending = store
        .list_pending_outbox_operations(10)
        .expect("pending lists");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].kind, OutboxOperationKind::Move);
}

#[test]
fn message_mark_not_junk_read_only_blocks_without_local_or_outbox_change() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("readonly@example.com");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let junk = folder_for_test(account.id, "Junk", SpecialUse::Junk);
    let message = message_for_test(account.id, junk.id, "not-junk");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store.insert_folder(&junk).expect("junk inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    let config = read_only_policy_config(&account.email);

    let error = execute_message_mark_not_junk(&store, &config, message.id, inbox.id, false)
        .expect_err("read-only not junk must fail");
    assert!(error.contains("read-only"), "{error}");
    assert_eq!(
        store
            .message_envelope(message.id)
            .expect("message reads")
            .folder_id,
        junk.id
    );
    assert!(
        store
            .list_pending_outbox_operations(10)
            .expect("pending lists")
            .is_empty()
    );
}

#[test]
fn message_mark_junk_exchange_enqueues_move_only() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let mut account = account_for_test("exchange@example.com");
    account.protocol = ProtocolKind::Exchange;
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let junk = folder_for_test(account.id, "Junk", SpecialUse::Junk);
    let message = message_for_test(account.id, inbox.id, "junk");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store.insert_folder(&junk).expect("junk inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");

    let result = execute_message_batch(
        &store,
        &AppConfig::default(),
        MessageBatchRequestDto {
            message_ids: vec![message.id.to_string()],
            action: MessageBatchActionDto::MarkJunk,
            batch_limit: None,
        },
    )
    .expect("exchange junk queues");
    assert_eq!(result.success_count, 1);
    assert_eq!(result.queued_sync_operation_ids.len(), 1);
    let pending = store
        .list_pending_outbox_operations(10)
        .expect("pending lists");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].kind, OutboxOperationKind::Move);
}

#[test]
fn managesieve_endpoint_uses_persisted_imap_host_and_rejects_exchange() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("imap@example.com");
    store.insert_account(&account).expect("account inserts");
    store
        .upsert_account_server_config(&AccountServerConfig {
            account_id: account.id,
            source: "manual".to_owned(),
            domain: "example.com".to_owned(),
            incoming: MailServerPreset {
                host: "imap.example.com".to_owned(),
                port: 993,
                security: SocketSecurity::Ssl,
            },
            outgoing: MailServerPreset {
                host: "smtp.example.com".to_owned(),
                port: 465,
                security: SocketSecurity::Ssl,
            },
            auth_hint: "app_password".to_owned(),
            incoming_username: Some("imap-user".to_owned()),
            outgoing_username: None,
        })
        .expect("server config");
    let (host, port, username) =
        resolve_managesieve_endpoint(&store, &account, "", None, "").expect("imap sieve target");
    assert_eq!(host, "imap.example.com");
    assert_eq!(port, mailbox_backends::MANAGESIEVE_PORT);
    assert_eq!(username, "imap-user");

    let mut exchange = account_for_test("ex@example.com");
    exchange.protocol = ProtocolKind::Exchange;
    store.insert_account(&exchange).expect("exchange inserts");
    let error = resolve_managesieve_endpoint(&store, &exchange, "", None, "")
        .expect_err("exchange blocked");
    assert!(error.contains("IMAP"), "{error}");

    let mismatch = resolve_managesieve_endpoint(&store, &account, "evil.example", None, "")
        .expect_err("foreign host blocked");
    assert!(mismatch.contains("主机"), "{mismatch}");
}
