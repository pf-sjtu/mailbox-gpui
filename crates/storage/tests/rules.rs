//! 过滤规则与转发（19）存储层测试：规则 CRUD、转发目标状态、vacation 去重。

use mailbox_core::{
    Account, AccountStatus, AuthType, ConditionField, ConditionOp, EmailAddress, Folder,
    ForwardStatus, ForwardTarget, MailRule, MessageEnvelope, ProtocolKind, RuleAction,
    RuleActionKind, RuleCondition, RuleMatchKind, SpecialUse,
};
use mailbox_storage::MailboxStore;
use uuid::Uuid;

fn seed_account(store: &MailboxStore) -> Account {
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    store.insert_account(&account).expect("account inserts");
    account
}

#[test]
fn mail_rule_roundtrip_preserves_conditions_and_actions() {
    let store = MailboxStore::open(":memory:").expect("opens");
    let account = seed_account(&store);
    let rule = MailRule {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "发票归档".to_owned(),
        enabled: true,
        priority: 5,
        match_kind: RuleMatchKind::All,
        conditions: vec![
            RuleCondition {
                field: ConditionField::From,
                op: ConditionOp::Contains,
                value: "billing@vendor.com".to_owned(),
            },
            RuleCondition {
                field: ConditionField::Subject,
                op: ConditionOp::Contains,
                value: "发票".to_owned(),
            },
        ],
        actions: vec![
            RuleAction {
                kind: RuleActionKind::MoveToFolder,
                argument: "Finance".to_owned(),
            },
            RuleAction {
                kind: RuleActionKind::Flag,
                argument: String::new(),
            },
        ],
        stop_after_match: true,
    };
    store.upsert_mail_rule(&rule).expect("rule inserts");

    let loaded = store.list_mail_rules(account.id).expect("list");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0], rule);

    let mut updated = rule.clone();
    updated.enabled = false;
    updated.name = "停用".to_owned();
    store.upsert_mail_rule(&updated).expect("rule updates");
    assert_eq!(store.list_mail_rules(account.id).expect("list")[0], updated);

    assert!(store.delete_mail_rule(rule.id).expect("delete"));
    assert!(store.list_mail_rules(account.id).expect("list").is_empty());
}

#[test]
fn forward_target_status_transitions() {
    let store = MailboxStore::open(":memory:").expect("opens");
    let account = seed_account(&store);
    let target = ForwardTarget {
        id: Uuid::new_v4(),
        account_id: account.id,
        address: "assistant@x.com".to_owned(),
        status: ForwardStatus::Pending,
        keep_copy: true,
    };
    store.upsert_forward_target(&target).expect("inserts");
    assert_eq!(
        store.list_forward_targets(account.id).expect("list")[0].status,
        ForwardStatus::Pending
    );

    let verified = ForwardTarget {
        status: ForwardStatus::Verified,
        ..target.clone()
    };
    store.upsert_forward_target(&verified).expect("updates");
    let loaded = store.list_forward_targets(account.id).expect("list");
    assert_eq!(loaded.len(), 1, "按 account+address 唯一");
    assert_eq!(loaded[0].status, ForwardStatus::Verified);

    assert!(store.delete_forward_target(target.id).expect("delete"));
}

#[test]
fn vacation_dedup_within_window() {
    let store = MailboxStore::open(":memory:").expect("opens");
    let account = seed_account(&store);
    let window = 86_400; // 1 天
    // 首次回复：应回复并记录。
    assert!(
        store
            .vacation_should_reply_and_record(account.id, "Sender@X.com", 1_000, window)
            .expect("first")
    );
    // 窗口内再来：去重不回复。
    assert!(
        !store
            .vacation_should_reply_and_record(account.id, "sender@x.com", 1_500, window)
            .expect("dedup")
    );
    // 超过窗口：再次回复。
    assert!(
        store
            .vacation_should_reply_and_record(
                account.id,
                "sender@x.com",
                1_000 + window + 1,
                window
            )
            .expect("after window")
    );
}

#[test]
fn rule_applied_actions_are_idempotent_per_message_kind_and_argument() {
    let store = MailboxStore::open(":memory:").expect("opens");
    let account = seed_account(&store);
    let folder = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Inbox".to_owned(),
        path: "INBOX".to_owned(),
        special_use: Some(SpecialUse::Inbox),
        subscribed: true,
        parent_id: None,
    };
    store.insert_folder(&folder).expect("folder");
    let message = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account.id,
        folder_id: folder.id,
        from: EmailAddress {
            display_name: None,
            address: "a@b.com".to_owned(),
        },
        subject: "hi".to_owned(),
        snippet: String::new(),
        seen: false,
        flagged: false,
        pinned: false,
        has_attachment: false,
        date_epoch: None,
        thread_id: None,
        rfc_message_id: None,
        in_reply_to: None,
        snoozed_until_epoch: None,
        category_bucket: None,
        sub_kind: None,
        extracted_code: None,
        is_vip: false,
    };
    store.insert_message_envelope(&message).expect("message");

    assert!(
        !store
            .rule_action_already_applied(message.id, "copy_to_folder", "Archive")
            .expect("empty")
    );
    store
        .record_rule_action(message.id, "copy_to_folder", "Archive")
        .expect("record");
    store
        .record_rule_action(message.id, "copy_to_folder", "Archive")
        .expect("repeat");
    assert!(
        store
            .rule_action_already_applied(message.id, "copy_to_folder", "Archive")
            .expect("recorded")
    );
    assert!(
        !store
            .rule_action_already_applied(message.id, "copy_to_folder", "Other")
            .expect("other target")
    );
    assert!(
        !store
            .rule_action_already_applied(message.id, "forward", "Archive")
            .expect("other kind")
    );
}
