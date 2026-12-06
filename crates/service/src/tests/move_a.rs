use super::*;

#[test]
fn message_move_blocks_read_only_account_without_local_change_or_outbox() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("readonly@example.com");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let archive = folder_for_test(account.id, "Archive", SpecialUse::Archive);
    let message = message_for_test(account.id, inbox.id, "move");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store.insert_folder(&archive).expect("archive inserts");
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

    let error = execute_message_move(&store, &config, message.id, archive.id)
        .expect_err("read-only move must fail");

    assert!(error.contains("read-only"), "{error}");
    assert_eq!(
        store
            .message_envelope(message.id)
            .expect("message reads")
            .folder_id,
        inbox.id
    );
    assert!(
        store
            .list_pending_outbox_operations(10)
            .expect("pending lists")
            .is_empty()
    );
}

#[test]
fn message_move_pop3_stays_local_without_outbox() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let mut account = account_for_test("pop3@example.com");
    account.protocol = ProtocolKind::Pop3Smtp;
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let archive = folder_for_test(account.id, "Archive", SpecialUse::Archive);
    let message = message_for_test(account.id, inbox.id, "move");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store.insert_folder(&archive).expect("archive inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");

    let result = execute_message_move(&store, &AppConfig::default(), message.id, archive.id)
        .expect("pop3 local move");
    assert!(result.queued_sync_operation_id.is_none());
    assert_eq!(
        store
            .message_envelope(message.id)
            .expect("message reads")
            .folder_id,
        archive.id
    );
    assert!(
        store
            .list_pending_outbox_operations(10)
            .expect("pending lists")
            .is_empty()
    );
}

#[test]
fn message_move_exchange_enqueues_outbox() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let mut account = account_for_test("exchange@example.com");
    account.protocol = ProtocolKind::Exchange;
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let archive = folder_for_test(account.id, "Archive", SpecialUse::Archive);
    let message = message_for_test(account.id, inbox.id, "move");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store.insert_folder(&archive).expect("archive inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");

    let result = execute_message_move(&store, &AppConfig::default(), message.id, archive.id)
        .expect("exchange move queues");
    assert!(result.queued_sync_operation_id.is_some());
    assert_eq!(
        store
            .list_pending_outbox_operations(10)
            .expect("pending lists")
            .len(),
        1
    );
}

#[test]
fn rules_apply_copy_to_folder_creates_local_copy() {
    let temp = tempfile::tempdir().expect("temp");
    let paths = AppPaths::from_config_dir(temp.path());
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("imap@example.com");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let archive = folder_for_test(account.id, "Archive", SpecialUse::Archive);
    let mut message = message_for_test(account.id, inbox.id, "invoice copy");
    message.from.address = "billing@vendor.com".to_owned();
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store.insert_folder(&archive).expect("archive inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    store
        .upsert_mail_rule(&mailbox_core::MailRule {
            id: Uuid::new_v4(),
            account_id: account.id,
            name: "copy invoices".to_owned(),
            enabled: true,
            priority: 1,
            match_kind: mailbox_core::RuleMatchKind::All,
            conditions: vec![mailbox_core::RuleCondition {
                field: mailbox_core::ConditionField::From,
                op: mailbox_core::ConditionOp::Contains,
                value: "billing@vendor.com".to_owned(),
            }],
            actions: vec![mailbox_core::RuleAction {
                kind: mailbox_core::RuleActionKind::CopyToFolder,
                argument: archive.path.clone(),
            }],
            stop_after_match: false,
        })
        .expect("rule upserts");

    let result =
        apply_inbox_recent_with_store(&store, &AppConfig::default(), &paths, account.id, 50)
            .expect("apply");
    assert_eq!(result.applied, 1);
    assert_eq!(
        store
            .list_message_envelopes_by_folder(inbox.id, 10, 0)
            .expect("inbox")
            .len(),
        1
    );
    assert_eq!(
        store
            .list_message_envelopes_by_folder(archive.id, 10, 0)
            .expect("archive")
            .len(),
        1
    );

    let second =
        apply_inbox_recent_with_store(&store, &AppConfig::default(), &paths, account.id, 50)
            .expect("apply again");
    assert_eq!(second.applied, 0);
    assert_eq!(
        store
            .list_message_envelopes_by_folder(archive.id, 10, 0)
            .expect("archive still one copy")
            .len(),
        1
    );
}

#[test]
fn rules_apply_flag_enqueues_set_flags() {
    let temp = tempfile::tempdir().expect("temp");
    let paths = AppPaths::from_config_dir(temp.path());
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("imap@example.com");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let message = message_for_test(account.id, inbox.id, "star me");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    store
        .upsert_mail_rule(&mailbox_core::MailRule {
            id: Uuid::new_v4(),
            account_id: account.id,
            name: "flag".to_owned(),
            enabled: true,
            priority: 1,
            match_kind: mailbox_core::RuleMatchKind::All,
            conditions: vec![mailbox_core::RuleCondition {
                field: mailbox_core::ConditionField::Subject,
                op: mailbox_core::ConditionOp::Contains,
                value: "star".to_owned(),
            }],
            actions: vec![mailbox_core::RuleAction {
                kind: mailbox_core::RuleActionKind::Flag,
                argument: String::new(),
            }],
            stop_after_match: false,
        })
        .expect("rule upserts");

    let result =
        apply_inbox_recent_with_store(&store, &AppConfig::default(), &paths, account.id, 50)
            .expect("apply");
    assert_eq!(result.applied, 1);
    assert!(
        store
            .message_envelope(message.id)
            .expect("envelope")
            .flagged
    );
    let pending = store.list_pending_outbox_operations(10).expect("pending");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].kind, OutboxOperationKind::SetFlags);
}

#[test]
fn rules_apply_forward_queues_pending_send() {
    let temp = tempfile::tempdir().expect("temp");
    let paths = AppPaths::from_config_dir(temp.path());
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("imap@example.com");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let message = message_for_test(account.id, inbox.id, "please forward");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    attach_rfc822_body(
        &store,
        &paths,
        message.id,
        "From: alice@example.com\r\nSubject: please forward\r\n\r\nbody",
    );
    store
        .upsert_mail_rule(&mailbox_core::MailRule {
            id: Uuid::new_v4(),
            account_id: account.id,
            name: "fwd".to_owned(),
            enabled: true,
            priority: 1,
            match_kind: mailbox_core::RuleMatchKind::All,
            conditions: vec![mailbox_core::RuleCondition {
                field: mailbox_core::ConditionField::Subject,
                op: mailbox_core::ConditionOp::Contains,
                value: "forward".to_owned(),
            }],
            actions: vec![mailbox_core::RuleAction {
                kind: mailbox_core::RuleActionKind::Forward,
                argument: "assistant@example.com".to_owned(),
            }],
            stop_after_match: false,
        })
        .expect("rule upserts");

    let result =
        apply_inbox_recent_with_store(&store, &AppConfig::default(), &paths, account.id, 50)
            .expect("apply");
    assert_eq!(result.applied, 0);
    assert_eq!(result.pending_forwards.len(), 1);
    assert_eq!(result.pending_forwards[0].0, message.id);
    assert_eq!(result.pending_forwards[0].1, "assistant@example.com");
}
