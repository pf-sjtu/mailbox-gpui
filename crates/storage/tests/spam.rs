//! 垃圾邮件（18）存储层测试：发件人黑白名单、贝叶斯训练/加载、Junk 清理范围。

use mailbox_core::{
    Account, AccountStatus, AuthType, BayesLabel, Folder, MessageEnvelope, ProtocolKind,
    SenderFilter, SenderFilterKind, SenderFilterScope, SpecialUse, evaluate_sender,
    tokenize_for_bayes,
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
fn sender_filters_scope_to_account_plus_global() {
    let store = MailboxStore::open(":memory:").expect("opens");
    let account = seed_account(&store);
    let global = SenderFilter {
        id: Uuid::new_v4(),
        account_id: None,
        kind: SenderFilterKind::Block,
        scope: SenderFilterScope::Domain,
        pattern: "spam.com".to_owned(),
    };
    let scoped = SenderFilter {
        id: Uuid::new_v4(),
        account_id: Some(account.id),
        kind: SenderFilterKind::Allow,
        scope: SenderFilterScope::Address,
        pattern: "boss@work.com".to_owned(),
    };
    store.upsert_sender_filter(&global).expect("global inserts");
    store.upsert_sender_filter(&scoped).expect("scoped inserts");

    let filters = store.list_sender_filters(account.id).expect("list");
    assert_eq!(filters.len(), 2);
    assert_eq!(
        evaluate_sender(&filters, "promo@spam.com"),
        mailbox_core::SenderListDecision::Blocked
    );
    assert_eq!(
        evaluate_sender(&filters, "boss@work.com"),
        mailbox_core::SenderListDecision::Allowed
    );

    assert!(store.delete_sender_filter(scoped.id).expect("delete"));
    assert_eq!(
        store.list_sender_filters(account.id).expect("list").len(),
        1
    );
}

#[test]
fn global_filter_upsert_is_idempotent_not_duplicated() {
    let store = MailboxStore::open(":memory:").expect("opens");
    let account = seed_account(&store);
    // 重复 upsert 同一条全局规则（account_id=NULL）不应产生重复行。
    for _ in 0..3 {
        store
            .upsert_sender_filter(&SenderFilter {
                id: Uuid::new_v4(),
                account_id: None,
                kind: SenderFilterKind::Block,
                scope: SenderFilterScope::Domain,
                pattern: "spam.com".to_owned(),
            })
            .expect("upsert");
    }
    let filters = store.list_sender_filters(account.id).expect("list");
    assert_eq!(filters.len(), 1, "全局规则重复 upsert 应幂等");
}

#[test]
fn bayes_training_persists_and_reloads() {
    let store = MailboxStore::open(":memory:").expect("opens");
    let account = seed_account(&store);
    for _ in 0..4 {
        store
            .bayes_train(
                account.id,
                &tokenize_for_bayes("free prize money winner claim"),
                BayesLabel::Spam,
            )
            .expect("spam train");
        store
            .bayes_train(
                account.id,
                &tokenize_for_bayes("project meeting agenda review notes"),
                BayesLabel::Ham,
            )
            .expect("ham train");
    }
    let model = store.bayes_model(account.id).expect("model loads");
    assert_eq!(model.spam_messages, 4);
    assert_eq!(model.ham_messages, 4);
    let spammy = model
        .spam_probability(&tokenize_for_bayes("claim free money prize"))
        .expect("trained");
    assert!(spammy > 0.6, "spammy={spammy}");
}

#[test]
fn junk_cleanup_targets_only_junk_and_age() {
    let store = MailboxStore::open(":memory:").expect("opens");
    let account = seed_account(&store);
    let junk = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Junk".to_owned(),
        path: "Junk".to_owned(),
        special_use: Some(SpecialUse::Junk),
        subscribed: true,
        parent_id: None,
    };
    store.insert_folder(&junk).expect("folder inserts");
    let message = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account.id,
        folder_id: junk.id,
        from: mailbox_core::EmailAddress {
            display_name: None,
            address: "spam@spam.com".to_owned(),
        },
        subject: "x".to_owned(),
        snippet: "x".to_owned(),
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
    store
        .insert_message_envelope(&message)
        .expect("message inserts");

    // 刚到达的垃圾邮件不应被 30 天清理删除。
    let deleted = store
        .delete_junk_messages_older_than(account.id, 30)
        .expect("cleanup runs");
    assert_eq!(deleted, 0);
    assert_eq!(store.message_count().expect("count"), 1);

    store
        .set_message_created_at(message.id, "2000-01-01 00:00:00")
        .expect("backdate");
    let aged = store
        .list_special_use_messages_older_than(account.id, "junk", 30)
        .expect("lists aged");
    assert_eq!(aged.len(), 1);
    assert_eq!(aged[0].message_id, message.id);
    let deleted = store
        .delete_junk_messages_older_than(account.id, 30)
        .expect("cleanup deletes aged");
    assert_eq!(deleted, 1);
    assert_eq!(store.message_count().expect("count after"), 0);
}
