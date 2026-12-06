//! 新邮件系统通知候选与点击定位载荷测试。

use mailbox_core::{
    Account, AccountStatus, AuthType, Contact, ContactEmail, ContactEmailKind, ContactRecord,
    ContactSource, DoNotDisturbSchedule, EmailAddress, Folder, MessageEnvelope, NotificationMode,
    NotificationPreference, NotificationPriority, ProtocolKind, SpecialUse,
};
use mailbox_storage::{MailboxStore, NotificationDispatchAction};
use uuid::Uuid;

#[path = "notifications/dispatch_burst.rs"]
mod dispatch_burst;

#[test]
fn builds_new_mail_notification_for_inbox_message() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, inbox) = seed_account_and_folder(&store, Some(SpecialUse::Inbox));
    let message = message(
        account.id,
        inbox.id,
        "Quarterly portfolio review and risk notes",
    );
    store
        .insert_message_envelope(&message)
        .expect("message inserts");

    let notification = store
        .new_mail_notification_candidate(message.id, true, 18)
        .expect("notification candidate checks")
        .expect("inbox new mail notifies");

    assert_eq!(notification.account_id, account.id);
    assert_eq!(notification.message_id, message.id);
    assert_eq!(notification.folder_id, inbox.id);
    assert_eq!(notification.sender, "Alice");
    assert_eq!(notification.subject, "Quarterly portfol...");
    assert!(notification.action_json.contains(&message.id.to_string()));
}

#[test]
fn notification_intents_are_deduplicated_by_commit_and_message_before_dispatch() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, inbox) = seed_account_and_folder(&store, Some(SpecialUse::Inbox));
    let message = message(account.id, inbox.id, "Intent subject");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    let candidate = store
        .new_mail_notification_candidate(message.id, true, 80)
        .expect("candidate builds")
        .expect("inbox candidate");

    assert_eq!(
        store
            .persist_notification_intents_for_commit(
                "sync-commit-1",
                std::slice::from_ref(&candidate)
            )
            .expect("first intent persists"),
        1
    );
    assert_eq!(
        store
            .persist_notification_intents_for_commit("sync-commit-1", &[candidate])
            .expect("duplicate is harmless"),
        0
    );
    let intents = store
        .list_pending_notification_intents(10)
        .expect("pending intents list");
    assert_eq!(intents.len(), 1);
    assert_eq!(intents[0].commit_id, "sync-commit-1");
    assert_eq!(intents[0].notification.message_id, message.id);
    store
        .mark_notification_intent_delivered("sync-commit-1", message.id, 1_800_000_000)
        .expect("intent completion persists");
    assert!(
        store
            .list_pending_notification_intents(10)
            .expect("delivered intent is absent")
            .is_empty()
    );
}

#[test]
fn suppresses_history_and_non_inbox_notifications() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, sent) = seed_account_and_folder(&store, Some(SpecialUse::Sent));
    let sent_message = message(account.id, sent.id, "Sent message");
    store
        .insert_message_envelope(&sent_message)
        .expect("message inserts");

    assert!(
        store
            .new_mail_notification_candidate(sent_message.id, true, 80)
            .expect("candidate checks")
            .is_none()
    );

    let inbox = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Inbox".to_owned(),
        path: "INBOX".to_owned(),
        special_use: Some(SpecialUse::Inbox),
        subscribed: true,
        parent_id: None,
    };
    store.insert_folder(&inbox).expect("inbox inserts");
    let historical = message(account.id, inbox.id, "Old mail");
    store
        .insert_message_envelope(&historical)
        .expect("historical message inserts");

    assert!(
        store
            .new_mail_notification_candidate(historical.id, false, 80)
            .expect("candidate checks")
            .is_none()
    );
}

#[test]
fn records_delivered_notification_for_deduplication() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, inbox) = seed_account_and_folder(&store, Some(SpecialUse::Inbox));
    let message = message(account.id, inbox.id, "");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");

    let notification = store
        .new_mail_notification_candidate(message.id, true, 80)
        .expect("notification candidate checks")
        .expect("inbox new mail notifies");
    assert_eq!(notification.subject, "(无主题)");

    assert!(
        !store
            .mail_notification_already_delivered(message.id)
            .expect("delivery state reads")
    );
    store
        .record_mail_notification_delivered(message.id, 1_800_000_000)
        .expect("delivery records");
    assert!(
        store
            .mail_notification_already_delivered(message.id)
            .expect("delivery state reads")
    );
}

#[test]
fn vip_sender_gets_strong_notification_and_bypasses_normal_dnd() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, inbox) = seed_account_and_folder(&store, Some(SpecialUse::Inbox));
    store
        .upsert_contact(&vip_contact(account.id, "Alice VIP", "alice@example.com"))
        .expect("vip contact upserts");
    store
        .upsert_do_not_disturb_schedule(&DoNotDisturbSchedule {
            enabled: true,
            start_minute: 0,
            end_minute: 24 * 60,
            suppress_vip: false,
        })
        .expect("dnd upserts");
    let message = message(account.id, inbox.id, "VIP update");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");

    let decision = store
        .new_mail_notification_decision(message.id, true, 80, 9 * 60)
        .expect("notification decision checks")
        .expect("vip inbox new mail has a decision");

    assert_eq!(decision.priority, NotificationPriority::Vip);
    assert!(decision.strong_reminder);
    assert!(!decision.suppressed_by_dnd);
    assert_eq!(decision.notification.message_id, message.id);
}

#[test]
fn toast_summary_uses_latest_inbox_and_unread_total() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, inbox) = seed_account_and_folder(&store, Some(SpecialUse::Inbox));

    let older = MessageEnvelope {
        subject: "Older".to_owned(),
        snippet: "old snippet".to_owned(),
        date_epoch: Some(1_700_000_000),
        seen: false,
        ..message(account.id, inbox.id, "Older")
    };
    let newer = MessageEnvelope {
        from: EmailAddress {
            display_name: Some("OpenAI".to_owned()),
            address: "notify@openai.com".to_owned(),
        },
        subject: "账户安全提醒：异地登录".to_owned(),
        snippet: "检测到 fixture-address 两次异常登录，请核对账号安全。".to_owned(),
        date_epoch: Some(1_800_000_000),
        seen: false,
        ..message(account.id, inbox.id, "账户安全提醒：异地登录")
    };
    let read_msg = MessageEnvelope {
        subject: "Already read".to_owned(),
        date_epoch: Some(1_750_000_000),
        seen: true,
        ..message(account.id, inbox.id, "Already read")
    };
    store
        .insert_message_envelope(&older)
        .expect("older inserts");
    store
        .insert_message_envelope(&newer)
        .expect("newer inserts");
    store
        .insert_message_envelope(&read_msg)
        .expect("read inserts");

    assert!(
        store
            .new_mail_toast_summary(0)
            .expect("zero count")
            .is_none()
    );

    let summary = store
        .new_mail_toast_summary(3)
        .expect("toast summary")
        .expect("inbox has mail");
    assert_eq!(summary.new_count, 3);
    assert_eq!(summary.unread_count, 2); // older + newer
    assert_eq!(summary.sender, "OpenAI");
    assert_eq!(summary.subject, "账户安全提醒：异地登录");
    assert!(summary.snippet.contains("fixture-address"));
    assert_eq!(summary.date_epoch, Some(1_800_000_000));
    assert_eq!(summary.message_id, newer.id);
    assert!(summary.action_json.contains(&newer.id.to_string()));
}

#[test]
fn toast_summary_none_when_inbox_empty() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, sent) = seed_account_and_folder(&store, Some(SpecialUse::Sent));
    let sent_message = message(account.id, sent.id, "Sent only");
    store
        .insert_message_envelope(&sent_message)
        .expect("sent inserts");

    assert!(
        store
            .new_mail_toast_summary(2)
            .expect("toast summary")
            .is_none()
    );
    assert_eq!(store.count_inbox_unread_total().expect("unread total"), 0);
}

#[test]
fn normal_sender_is_suppressed_by_dnd_but_vip_is_suppressed_by_complete_dnd() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, inbox) = seed_account_and_folder(&store, Some(SpecialUse::Inbox));
    store
        .upsert_contact(&vip_contact(account.id, "Alice VIP", "alice@example.com"))
        .expect("vip contact upserts");
    store
        .upsert_do_not_disturb_schedule(&DoNotDisturbSchedule {
            enabled: true,
            start_minute: 0,
            end_minute: 24 * 60,
            suppress_vip: true,
        })
        .expect("dnd upserts");

    let vip_message = message(account.id, inbox.id, "VIP update");
    store
        .insert_message_envelope(&vip_message)
        .expect("vip message inserts");
    let normal_message = MessageEnvelope {
        from: EmailAddress {
            display_name: Some("Bob".to_owned()),
            address: "bob@example.com".to_owned(),
        },
        ..message(account.id, inbox.id, "Normal update")
    };
    store
        .insert_message_envelope(&normal_message)
        .expect("normal message inserts");

    let vip_decision = store
        .new_mail_notification_decision(vip_message.id, true, 80, 10 * 60)
        .expect("vip notification decision checks")
        .expect("vip inbox new mail has a decision");
    let normal_decision = store
        .new_mail_notification_decision(normal_message.id, true, 80, 10 * 60)
        .expect("normal notification decision checks")
        .expect("normal inbox new mail has a decision");

    assert_eq!(vip_decision.priority, NotificationPriority::Vip);
    assert!(vip_decision.suppressed_by_dnd);
    assert!(vip_decision.strong_reminder);
    assert_eq!(normal_decision.priority, NotificationPriority::Normal);
    assert!(normal_decision.suppressed_by_dnd);
    assert!(!normal_decision.strong_reminder);
}

#[test]
fn missing_sender_address_cannot_stall_notification_decisions() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, inbox) = seed_account_and_folder(&store, Some(SpecialUse::Inbox));
    let mut notice = message(account.id, inbox.id, "Sender address unavailable");
    notice.from.address.clear();
    store
        .insert_message_envelope(&notice)
        .expect("notice inserts");
    store
        .upsert_do_not_disturb_schedule(&DoNotDisturbSchedule {
            enabled: true,
            start_minute: 0,
            end_minute: 24 * 60,
            suppress_vip: false,
        })
        .expect("dnd upserts");

    let decision = store
        .new_mail_notification_decision(notice.id, true, 80, 60)
        .expect("sender without an address is evaluated")
        .expect("new inbox mail has a decision");
    assert_eq!(decision.priority, NotificationPriority::Normal);
    assert!(decision.suppressed_by_dnd);
}

#[test]
fn dispatch_batch_keeps_fifo_and_applies_folder_state_and_account_vip_policy() {
    use NotificationDispatchAction::{Banner, CountOnly, Suppress};
    let store = MailboxStore::open(":memory:").unwrap();
    let (account, mut inbox) = seed_account_and_folder(&store, None);
    inbox.id = Uuid::new_v4();
    inbox.name = "Inbox".to_owned();
    inbox.path = "INBOX".to_owned();
    store.upsert_folder(&inbox).unwrap();
    let (other, other_inbox) = seed_account_and_folder(&store, Some(SpecialUse::Inbox));
    let mut archive = inbox.clone();
    archive.id = Uuid::new_v4();
    archive.name = "Archive".to_owned();
    archive.path = "Archive".to_owned();
    archive.special_use = Some(SpecialUse::Archive);
    store.insert_folder(&archive).unwrap();
    set_dispatch_preferences(&store, account.id, inbox.id);

    let mut candidates = Vec::new();
    let mut message_ids = Vec::new();
    for (owner, folder, sender) in [
        (account.id, inbox.id, "Alice+Work@Example.com"),
        (other.id, other_inbox.id, "Alice+Work@Example.com"),
        (account.id, inbox.id, "alice@example.com"),
        (account.id, inbox.id, "alice@example.com"),
        (account.id, inbox.id, "alice@example.com"),
        (account.id, inbox.id, ""),
    ] {
        let mut mail = message(owner, folder, "Burst item");
        mail.from.address = sender.to_owned();
        store.insert_message_envelope(&mail).unwrap();
        candidates.push(
            store
                .new_mail_notification_candidate(mail.id, true, 80)
                .unwrap()
                .unwrap(),
        );
        message_ids.push(mail.id);
    }
    store
        .persist_notification_intents_for_commit("burst", &candidates)
        .unwrap();
    store
        .update_message_flags(message_ids[2], Some(true), None)
        .unwrap();
    store
        .move_message_to_folder(message_ids[3], archive.id)
        .unwrap();
    store
        .record_mail_notification_delivered(message_ids[4], 42)
        .unwrap();
    let waiting = store
        .pending_notification_dispatch_batch(32, 75, true)
        .unwrap();
    assert_eq!(
        waiting
            .iter()
            .map(|(intent, _)| intent.notification.message_id)
            .collect::<Vec<_>>(),
        message_ids
    );
    assert_eq!(
        waiting
            .into_iter()
            .map(|(_, action)| action)
            .collect::<Vec<_>>(),
        [
            CountOnly,
            Suppress("DO_NOT_DISTURB"),
            Suppress("MESSAGE_ALREADY_READ"),
            Suppress("MESSAGE_MOVED"),
            Suppress("ALREADY_DELIVERED"),
            Suppress("DO_NOT_DISTURB"),
        ]
    );
    let outside_dnd = store
        .pending_notification_dispatch_batch(2, 30, true)
        .unwrap();
    assert_eq!(outside_dnd.len(), 2);
    assert_eq!(outside_dnd[1].1, Banner { sound: true });

    let disabled = store
        .pending_notification_dispatch_batch(32, 75, false)
        .unwrap();
    assert_eq!(disabled[0].1, Suppress("SYSTEM_DISABLED"));
    assert_eq!(disabled[4].1, Suppress("ALREADY_DELIVERED"));
}

fn set_dispatch_preferences(store: &MailboxStore, account_id: Uuid, inbox_id: Uuid) {
    store
        .upsert_contact(&vip_contact(account_id, "Alice VIP", "alice@example.com"))
        .unwrap();
    for (folder_id, mode) in [
        (None, NotificationMode::Off),
        (Some(inbox_id), NotificationMode::CountOnly),
    ] {
        store
            .upsert_notification_preference(&NotificationPreference {
                account_id,
                folder_id,
                mode,
                sound: false,
            })
            .unwrap();
    }
    store
        .upsert_do_not_disturb_schedule(&DoNotDisturbSchedule {
            enabled: true,
            start_minute: 60,
            end_minute: 120,
            suppress_vip: false,
        })
        .unwrap();
}

#[test]
fn notification_snapshot_rechecks_concurrent_mail_changes_and_same_batch_receipts() {
    use NotificationDispatchAction::{Banner, Suppress};
    let store = MailboxStore::open(":memory:").unwrap();
    let (account, inbox) = seed_account_and_folder(&store, Some(SpecialUse::Inbox));
    let mut archive = inbox.clone();
    archive.id = Uuid::new_v4();
    archive.path = "Archive".to_owned();
    archive.special_use = Some(SpecialUse::Archive);
    store.insert_folder(&archive).unwrap();
    let notice = message(account.id, inbox.id, "Two commits for one envelope");
    store.insert_message_envelope(&notice).unwrap();
    let candidate = store
        .new_mail_notification_candidate(notice.id, true, 80)
        .unwrap()
        .unwrap();
    for commit in ["earlier", "later"] {
        store
            .persist_notification_intents_for_commit(commit, std::slice::from_ref(&candidate))
            .unwrap();
    }
    let plan = store
        .pending_notification_dispatch_batch(32, 75, true)
        .unwrap();
    let action = Banner { sound: true };
    assert_eq!(
        plan.iter().map(|(_, action)| *action).collect::<Vec<_>>(),
        [action, action]
    );
    store
        .update_message_flags(notice.id, Some(true), None)
        .unwrap();
    assert_eq!(
        store
            .refresh_notification_dispatch_action("earlier", notice.id, action, 60)
            .unwrap(),
        Some(Suppress("MESSAGE_ALREADY_READ"))
    );
    store
        .update_message_flags(notice.id, Some(false), None)
        .unwrap();
    store.move_message_to_folder(notice.id, archive.id).unwrap();
    assert_eq!(
        store
            .refresh_notification_dispatch_action("later", notice.id, action, 60)
            .unwrap(),
        Some(Suppress("MESSAGE_MOVED"))
    );
    store.move_message_to_folder(notice.id, inbox.id).unwrap();
    store
        .mark_notification_intent_delivered("earlier", notice.id, 42)
        .unwrap();
    assert_eq!(
        store
            .refresh_notification_dispatch_action("earlier", notice.id, action, 60)
            .unwrap(),
        None
    );
    assert_eq!(
        store
            .refresh_notification_dispatch_action("later", notice.id, action, 60)
            .unwrap(),
        Some(Suppress("ALREADY_DELIVERED"))
    );

    let suppressed = store
        .mark_notification_intents_suppressed(&[
            ("earlier".to_owned(), notice.id, "DO_NOT_DISTURB"),
            ("later".to_owned(), notice.id, "ALREADY_DELIVERED"),
        ])
        .unwrap();
    assert_eq!(suppressed, 1, "finalized intent cannot be overwritten");
    assert!(
        store
            .list_pending_notification_intents(32)
            .unwrap()
            .is_empty()
    );
}

fn seed_account_and_folder(
    store: &MailboxStore,
    special_use: Option<SpecialUse>,
) -> (Account, Folder) {
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    store.insert_account(&account).expect("account inserts");
    let folder = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Folder".to_owned(),
        path: "Folder".to_owned(),
        special_use,
        subscribed: true,
        parent_id: None,
    };
    store.insert_folder(&folder).expect("folder inserts");
    (account, folder)
}

fn message(account_id: Uuid, folder_id: Uuid, subject: &str) -> MessageEnvelope {
    MessageEnvelope {
        id: Uuid::new_v4(),
        account_id,
        folder_id,
        from: EmailAddress {
            display_name: Some("Alice".to_owned()),
            address: "alice@example.com".to_owned(),
        },
        subject: subject.to_owned(),
        snippet: "Snippet".to_owned(),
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
    }
}

fn vip_contact(account_id: Uuid, display_name: &str, email: &str) -> ContactRecord {
    let contact_id = Uuid::new_v4();
    ContactRecord {
        contact: Contact {
            id: contact_id,
            account_id,
            display_name: display_name.to_owned(),
            family_name: None,
            given_name: None,
            sort_key: display_name.to_ascii_lowercase(),
            source: ContactSource::Manual,
            organization: None,
            title: None,
            notes: None,
            vip: true,
            is_deleted: false,
            rev: 1,
        },
        emails: vec![ContactEmail {
            id: Uuid::new_v4(),
            contact_id,
            address: email.to_owned(),
            kind: ContactEmailKind::Work,
            is_primary: true,
        }],
        phones: Vec::new(),
    }
}
