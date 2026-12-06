use super::*;

#[test]
fn rules_apply_forward_skips_list_mail_and_missing_headers() {
    let temp = tempfile::tempdir().expect("temp");
    let paths = AppPaths::from_config_dir(temp.path());
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("imap@example.com");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let listed = message_for_test(account.id, inbox.id, "please forward list");
    let bare = message_for_test(account.id, inbox.id, "please forward bare");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store
        .insert_message_envelope(&listed)
        .expect("message inserts");
    store
        .insert_message_envelope(&bare)
        .expect("message inserts");
    attach_rfc822_body(
        &store,
        &paths,
        listed.id,
        "From: list@example.com\r\nSubject: please forward list\r\nList-Id: <dev.example>\r\n\r\nbody",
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
    assert!(result.pending_forwards.is_empty());
}

#[test]
fn rules_apply_forward_skips_read_only_and_duplicate_target() {
    let temp = tempfile::tempdir().expect("temp");
    let paths = AppPaths::from_config_dir(temp.path());
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("readonly@example.com");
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
            actions: vec![
                mailbox_core::RuleAction {
                    kind: mailbox_core::RuleActionKind::Forward,
                    argument: "assistant@example.com".to_owned(),
                },
                mailbox_core::RuleAction {
                    kind: mailbox_core::RuleActionKind::Forward,
                    argument: "assistant@example.com".to_owned(),
                },
            ],
            stop_after_match: false,
        })
        .expect("rule upserts");

    let blocked = apply_inbox_recent_with_store(
        &store,
        &read_only_policy_config(&account.email),
        &paths,
        account.id,
        50,
    )
    .expect("apply read-only");
    assert_eq!(blocked.applied, 0);
    assert!(blocked.pending_forwards.is_empty());

    let writable =
        apply_inbox_recent_with_store(&store, &AppConfig::default(), &paths, account.id, 50)
            .expect("apply writable");
    assert_eq!(writable.applied, 0);
    assert_eq!(writable.pending_forwards.len(), 1);
}

#[test]
fn rules_apply_to_condition_reads_rfc822_headers() {
    let temp = tempfile::tempdir().expect("temp");
    let paths = AppPaths::from_config_dir(temp.path());
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("imap@example.com");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let message = message_for_test(account.id, inbox.id, "hello");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    attach_rfc822_body(
        &store,
        &paths,
        message.id,
        "From: Alice <alice@example.com>\r\nTo: Billing <billing@vendor.com>\r\nSubject: hello\r\n\r\nbody",
    );
    store
        .upsert_mail_rule(&mailbox_core::MailRule {
            id: Uuid::new_v4(),
            account_id: account.id,
            name: "to billing".to_owned(),
            enabled: true,
            priority: 1,
            match_kind: mailbox_core::RuleMatchKind::All,
            conditions: vec![mailbox_core::RuleCondition {
                field: mailbox_core::ConditionField::To,
                op: mailbox_core::ConditionOp::Contains,
                value: "billing@vendor.com".to_owned(),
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
    let preview = preview_rules_with_store(&store, &paths, message.id).expect("preview");
    assert_eq!(preview.len(), 1);
    assert_eq!(preview[0].kind, "flag");
}

#[test]
fn rules_preview_without_body_does_not_match_to_condition() {
    let temp = tempfile::tempdir().expect("temp");
    let paths = AppPaths::from_config_dir(temp.path());
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("imap@example.com");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let message = message_for_test(account.id, inbox.id, "hello");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    store
        .upsert_mail_rule(&mailbox_core::MailRule {
            id: Uuid::new_v4(),
            account_id: account.id,
            name: "to billing".to_owned(),
            enabled: true,
            priority: 1,
            match_kind: mailbox_core::RuleMatchKind::All,
            conditions: vec![mailbox_core::RuleCondition {
                field: mailbox_core::ConditionField::To,
                op: mailbox_core::ConditionOp::Contains,
                value: "billing@vendor.com".to_owned(),
            }],
            actions: vec![mailbox_core::RuleAction {
                kind: mailbox_core::RuleActionKind::Flag,
                argument: String::new(),
            }],
            stop_after_match: false,
        })
        .expect("rule upserts");

    let preview = preview_rules_with_store(&store, &paths, message.id).expect("preview");
    assert!(preview.is_empty());
    let result =
        apply_inbox_recent_with_store(&store, &AppConfig::default(), &paths, account.id, 50)
            .expect("apply");
    assert_eq!(result.applied, 0);
}
