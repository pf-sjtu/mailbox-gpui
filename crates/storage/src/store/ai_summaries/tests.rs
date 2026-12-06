//! 多级分类覆盖锁、Jev 候选收口、Snooze 与补全/列表查询单元测试。

use mailbox_core::{
    Account, AccountStatus, AuthType, CategoryBucket, CategorySource, ClassificationResult,
    EmailAddress, Folder, MessageEnvelope, ProtocolKind, ScheduledSend, ScheduledSendStatus,
    SpecialUse, SubKind,
};
use uuid::Uuid;

use crate::*;

fn make_account(status: AccountStatus) -> Account {
    Account {
        id: Uuid::new_v4(),
        email: format!("u-{}@example.com", Uuid::new_v4()),
        display_name: "Tester".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status,
    }
}

fn make_folder(account_id: Uuid, name: &str, special_use: Option<SpecialUse>) -> Folder {
    Folder {
        id: Uuid::new_v4(),
        account_id,
        name: name.to_owned(),
        path: name.to_owned(),
        special_use,
        subscribed: true,
        parent_id: None,
    }
}

fn make_message(
    account_id: Uuid,
    folder_id: Uuid,
    from: &str,
    subject: &str,
    date_epoch: i64,
) -> MessageEnvelope {
    MessageEnvelope {
        id: Uuid::new_v4(),
        account_id,
        folder_id,
        from: EmailAddress {
            display_name: Some("Sender".to_owned()),
            address: from.to_owned(),
        },
        subject: subject.to_owned(),
        snippet: "body snippet".to_owned(),
        seen: false,
        flagged: false,
        pinned: false,
        has_attachment: false,
        date_epoch: Some(date_epoch),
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

fn now_epoch() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
    )
    .unwrap_or(i64::MAX)
}

#[test]
fn completed_summary_without_grade_is_not_rendered_or_cleaned_as_zero() {
    let store = MailboxStore::open(":memory:").unwrap();
    let account = make_account(AccountStatus::Active);
    let folder = make_folder(account.id, "INBOX", Some(SpecialUse::Inbox));
    store.insert_account(&account).unwrap();
    store.insert_folder(&folder).unwrap();
    let mut ungraded = make_message(account.id, folder.id, "a@example.test", "Invoice", 1);
    let mut graded = make_message(account.id, folder.id, "b@example.test", "One-time code", 2);
    let (ungraded_thread, graded_thread) = (Uuid::new_v4(), Uuid::new_v4());
    ungraded.thread_id = Some(ungraded_thread);
    graded.thread_id = Some(graded_thread);
    for message in [&ungraded, &graded] {
        store.insert_message_envelope(message).unwrap();
    }
    store
        .upsert_message_ai_summary(ungraded.id, "旧分析", 2, None, false, 2)
        .unwrap();
    store
        .upsert_message_ai_summary_with_optional_importance(
            ungraded.id,
            "可读摘要",
            None,
            None,
            false,
            3,
        )
        .unwrap();
    store
        .upsert_message_ai_summary(graded.id, "一次性通知", 0, None, false, 3)
        .unwrap();

    let cleanup = store.list_ai_cleanup_candidates(5, 100).unwrap();
    assert_eq!(
        cleanup
            .into_iter()
            .map(|candidate| candidate.envelope.id)
            .collect::<Vec<_>>(),
        [graded.id]
    );
    assert_eq!(
        store
            .importance_by_message_ids(&[ungraded.id, graded.id])
            .unwrap(),
        HashMap::from([(graded.id, 0)])
    );
    assert_eq!(
        store
            .max_importance_by_thread_ids(&[ungraded_thread, graded_thread])
            .unwrap(),
        HashMap::from([(graded_thread, 0)])
    );
    let record = store.message_ai_summary(ungraded.id).unwrap().unwrap();
    assert_eq!(record.status, "done");
    assert_eq!(record.summary, "可读摘要");
    assert_eq!(record.effective_importance(), None);
}

#[test]
fn manual_category_override_blocks_l0_l1_l2_recompute() {
    let store = MailboxStore::open(":memory:").expect("open");
    let account = make_account(AccountStatus::Active);
    let inbox = make_folder(account.id, "INBOX", Some(SpecialUse::Inbox));
    let msg = make_message(account.id, inbox.id, "news@shop.com", "Promo", now_epoch());
    store.insert_account(&account).unwrap();
    store.insert_folder(&inbox).unwrap();
    store.insert_message_envelope(&msg).unwrap();

    store
        .set_message_category_override(msg.id, Some(CategoryBucket::Action))
        .unwrap();

    let l0 = ClassificationResult {
        category_bucket: CategoryBucket::Newsletter,
        sub_kind: None,
        extracted_code: None,
        source: CategorySource::L0,
        hard_priority: false,
        reason: "list_unsubscribe".to_owned(),
    };
    assert!(!store.apply_l0_classification(msg.id, &l0).unwrap());
    assert!(
        !store
            .merge_message_classification(
                msg.id,
                CategoryBucket::Newsletter,
                None,
                None,
                CategorySource::L1Jev,
                false,
            )
            .unwrap()
    );
    assert!(
        !store
            .merge_message_classification(
                msg.id,
                CategoryBucket::Screener,
                None,
                None,
                CategorySource::L2Llm,
                false,
            )
            .unwrap()
    );

    let mut envs = store
        .list_unified_inbox_envelopes_filtered(20, 0, Some("action"), now_epoch())
        .unwrap();
    assert_eq!(envs.len(), 1);
    assert_eq!(envs[0].id, msg.id);
    assert_eq!(envs[0].category_bucket.as_deref(), Some("action"));

    // 解锁覆盖后允许自动重算更新。
    store.set_message_category_override(msg.id, None).unwrap();
    assert!(store.apply_l0_classification(msg.id, &l0).unwrap());
    envs = store
        .list_unified_inbox_envelopes_filtered(20, 0, Some("newsletter"), now_epoch())
        .unwrap();
    assert_eq!(envs.len(), 1);
    assert_eq!(envs[0].id, msg.id);
}

#[test]
fn jev_candidates_and_counts_scope_active_folders_90d_and_ews_placeholder() {
    let store = MailboxStore::open(":memory:").expect("open");
    let now = now_epoch();

    let active = make_account(AccountStatus::Active);
    let disabled = make_account(AccountStatus::Disabled);
    store.insert_account(&active).unwrap();
    store.insert_account(&disabled).unwrap();

    let inbox = make_folder(active.id, "INBOX", Some(SpecialUse::Inbox));
    let trash = make_folder(active.id, "Trash", Some(SpecialUse::Trash));
    let junk = make_folder(active.id, "Junk", Some(SpecialUse::Junk));
    let sent = make_folder(active.id, "Sent", Some(SpecialUse::Sent));
    let drafts = make_folder(active.id, "Drafts", Some(SpecialUse::Drafts));
    let dis_inbox = make_folder(disabled.id, "INBOX", Some(SpecialUse::Inbox));
    for f in [&inbox, &trash, &junk, &sent, &drafts, &dis_inbox] {
        store.insert_folder(f).unwrap();
    }

    let valid_recent = make_message(active.id, inbox.id, "a@x.com", "Recent", now - 3_600);
    let stale_old = make_message(
        active.id,
        inbox.id,
        "a@x.com",
        "Stale 95d",
        now - 95 * 86_400,
    );
    let in_trash = make_message(active.id, trash.id, "a@x.com", "Trash", now - 60);
    let in_junk = make_message(active.id, junk.id, "a@x.com", "Junk", now - 60);
    let in_sent = make_message(active.id, sent.id, "a@x.com", "Sent", now - 60);
    let in_drafts = make_message(active.id, drafts.id, "a@x.com", "Drafts", now - 60);
    let in_disabled = make_message(disabled.id, dis_inbox.id, "a@x.com", "Disabled", now - 60);
    let ews_upgraded = make_message(active.id, inbox.id, "a@x.com", "EWS", now - 120);

    for m in [
        &valid_recent,
        &stale_old,
        &in_trash,
        &in_junk,
        &in_sent,
        &in_drafts,
        &in_disabled,
        &ews_upgraded,
    ] {
        store.insert_message_envelope(m).unwrap();
    }
    store
        .set_message_body_ref(ews_upgraded.id, "ews-item:placeholder-123")
        .unwrap();
    store
        .upsert_message_jev_grade(ews_upgraded.id, 3, "jev_envelope", Some("m"), false, now)
        .unwrap();

    let candidates = store.list_jev_grade_candidates(50).unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0], (valid_recent.id, JevGradeStage::Envelope));

    let counts = store.count_jev_grades().unwrap();
    // (待信封级=1, 待正文级=0 [ews-item: 排除], 已信封级=1, 已正文级=0)
    assert_eq!(counts, (1, 0, 1, 0));
}

#[test]
fn snooze_hides_filters_and_auto_unsnoozes_restoring_folder() {
    let store = MailboxStore::open(":memory:").expect("open");
    let now = now_epoch();
    let account = make_account(AccountStatus::Active);
    let inbox = make_folder(account.id, "INBOX", Some(SpecialUse::Inbox));
    let archive = make_folder(account.id, "Archive", Some(SpecialUse::Archive));
    store.insert_account(&account).unwrap();
    store.insert_folder(&inbox).unwrap();
    store.insert_folder(&archive).unwrap();

    let msg = make_message(account.id, inbox.id, "vip@x.com", "VIP task", now - 100);
    store.insert_message_envelope(&msg).unwrap();
    store
        .apply_l0_classification(
            msg.id,
            &ClassificationResult {
                category_bucket: CategoryBucket::Priority,
                sub_kind: Some(SubKind::Security),
                extracted_code: None,
                source: CategorySource::L0,
                hard_priority: true,
                reason: "security".to_owned(),
            },
        )
        .unwrap();

    let due_at = now + 300;
    store.snooze_message(msg.id, Some(due_at), now).unwrap();

    // 延后期间默认列表隐藏，snoozed 分类可见。
    assert!(
        store
            .list_unified_inbox_envelopes_filtered(20, 0, None, now)
            .unwrap()
            .is_empty()
    );
    let snoozed_list = store
        .list_unified_inbox_envelopes_filtered(20, 0, Some("snoozed"), now)
        .unwrap();
    assert_eq!(snoozed_list.len(), 1);
    assert_eq!(snoozed_list[0].snoozed_until_epoch, Some(due_at));

    // 到期自动唤醒解除延后。
    let unsnoozed = store.unsnooze_due_messages(due_at).unwrap();
    assert_eq!(unsnoozed, vec![msg.id]);
    let restored = store
        .list_unified_inbox_envelopes_filtered(20, 0, Some("priority"), due_at)
        .unwrap();
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].snoozed_until_epoch, None);
    assert_eq!(restored[0].sub_kind.as_deref(), Some("security"));
}

#[test]
fn autocomplete_merges_sent_and_scheduled_send_recipients() {
    let store = MailboxStore::open(":memory:").expect("open");
    let now = now_epoch();
    let account = make_account(AccountStatus::Active);
    let sent = make_folder(account.id, "Sent", Some(SpecialUse::Sent));
    let drafts = make_folder(account.id, "Drafts", Some(SpecialUse::Drafts));
    store.insert_account(&account).unwrap();
    store.insert_folder(&sent).unwrap();
    store.insert_folder(&drafts).unwrap();

    let sent_msg = make_message(account.id, sent.id, &account.email, "Sent subj", now - 200);
    let draft_msg = make_message(
        account.id,
        drafts.id,
        &account.email,
        "Sched subj",
        now - 100,
    );
    store.insert_message_envelope(&sent_msg).unwrap();
    store.insert_message_envelope(&draft_msg).unwrap();
    store
        .record_recipient_history(
            account.id,
            &[
                mailbox_core::EmailAddress {
                    display_name: Some("Bob Lee".to_owned()),
                    address: "bob.sent@example.org".to_owned(),
                },
                mailbox_core::EmailAddress {
                    display_name: Some("Carol".to_owned()),
                    address: "carol.sched@example.org".to_owned(),
                },
            ],
        )
        .unwrap();

    let scheduled = ScheduledSend {
        id: Uuid::new_v4(),
        account_id: account.id,
        draft_message_id: draft_msg.id,
        scheduled_at_epoch_secs: now + 10,
        status: ScheduledSendStatus::Pending,
        remote_message_id: None,
        last_error: None,
    };
    store.insert_scheduled_send(&scheduled).unwrap();

    let bob = store
        .autocomplete_recipients(account.id, "bob.sent", 8)
        .unwrap();
    assert_eq!(bob.len(), 1);
    assert_eq!(bob[0].address, "bob.sent@example.org");
    assert_eq!(bob[0].display_name.as_deref(), Some("Bob Lee"));

    let carol = store
        .autocomplete_recipients(account.id, "carol.sched", 8)
        .unwrap();
    assert_eq!(carol.len(), 1);
    assert_eq!(carol[0].address, "carol.sched@example.org");
    assert!(
        store
            .pending_scheduled_send_for_draft(draft_msg.id)
            .unwrap()
            .is_some()
    );
}
