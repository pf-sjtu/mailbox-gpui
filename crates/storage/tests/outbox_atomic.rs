//! A02/A03：单封 move/copy/flags 与 outbox 组合事务 + 复制继承搜索索引测试。

use mailbox_core::{
    Account, AccountStatus, AuthType, EmailAddress, Folder, MessageEnvelope, OutboxOperation,
    OutboxOperationKind, OutboxOperationStatus, ProtocolKind, SpecialUse,
};
use mailbox_storage::MailboxStore;
use uuid::Uuid;

fn seed(store: &MailboxStore) -> (Account, Folder, Folder) {
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let inbox = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Inbox".to_owned(),
        path: "INBOX".to_owned(),
        special_use: Some(SpecialUse::Inbox),
        subscribed: true,
        parent_id: None,
    };
    let archive = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Archive".to_owned(),
        path: "Archive".to_owned(),
        special_use: Some(SpecialUse::Archive),
        subscribed: true,
        parent_id: None,
    };
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store.insert_folder(&archive).expect("archive inserts");
    (account, inbox, archive)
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
        snippet: subject.to_owned(),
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

fn outbox_op(account_id: Uuid, kind: OutboxOperationKind) -> OutboxOperation {
    OutboxOperation {
        id: Uuid::new_v4(),
        account_id,
        kind,
        payload_json: "{}".to_owned(),
        status: OutboxOperationStatus::Pending,
        retry_count: 0,
        last_error_json: None,
    }
}

#[test]
fn move_with_outbox_commits_local_change_and_intent_together() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let db_path = temp_dir.path().join("mailbox.sqlite");
    {
        let store = MailboxStore::open(&db_path).expect("store opens");
        let (account, inbox, archive) = seed(&store);
        let message = message(account.id, inbox.id, "move me");
        store
            .insert_message_envelope(&message)
            .expect("message inserts");
        let op = outbox_op(account.id, OutboxOperationKind::Move);
        store
            .move_message_to_folder_with_outbox(message.id, archive.id, std::slice::from_ref(&op))
            .expect("combined move commits");
    }
    // 重开库验证：本地移动与 outbox 意图同时持久化。
    let store = MailboxStore::open(&db_path).expect("store reopens");
    let (_, inbox, archive) = {
        let account = store
            .list_accounts()
            .expect("accounts list")
            .into_iter()
            .next()
            .expect("account exists");
        let folders = store.list_folders(account.id).expect("folders list");
        let inbox = folders
            .iter()
            .find(|f| f.special_use == Some(SpecialUse::Inbox))
            .expect("inbox")
            .clone();
        let archive = folders
            .iter()
            .find(|f| f.special_use == Some(SpecialUse::Archive))
            .expect("archive")
            .clone();
        (account, inbox, archive)
    };
    let moved = store
        .list_message_envelopes_by_folder(archive.id, 10, 0)
        .expect("archive lists");
    assert_eq!(moved.len(), 1);
    assert!(
        store
            .list_message_envelopes_by_folder(inbox.id, 10, 0)
            .expect("inbox lists")
            .is_empty()
    );
    let pending = store
        .list_pending_outbox_operations(10)
        .expect("outbox lists");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].kind, OutboxOperationKind::Move);
}

#[test]
fn move_with_outbox_conflict_rolls_back_local_change() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, inbox, archive) = seed(&store);
    let message = message(account.id, inbox.id, "stay");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    // 故障注入：重复 operation id 使 outbox INSERT 冲突。
    let existing = outbox_op(account.id, OutboxOperationKind::Move);
    store
        .enqueue_outbox_operation(&existing)
        .expect("existing op inserts");
    let conflicting = OutboxOperation {
        id: existing.id,
        ..outbox_op(account.id, OutboxOperationKind::Move)
    };

    let result = store.move_message_to_folder_with_outbox(message.id, archive.id, &[conflicting]);
    assert!(result.is_err(), "conflicting outbox id must fail");
    assert_eq!(
        store
            .message_envelope(message.id)
            .expect("message reads")
            .folder_id,
        inbox.id,
        "local move must roll back"
    );
    let pending = store
        .list_pending_outbox_operations(10)
        .expect("outbox lists");
    assert_eq!(
        pending.len(),
        1,
        "no orphan intent beyond the pre-seeded op"
    );
}

#[test]
fn copy_with_outbox_conflict_rolls_back_copy() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, inbox, archive) = seed(&store);
    let message = message(account.id, inbox.id, "copy me");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    store
        .index_message_content(
            message.id,
            "Alice <alice@example.com>",
            "bob@example.com",
            "copy me",
            "deep body token unambiguous",
            "invoice.pdf",
        )
        .expect("index inserts");
    let existing = outbox_op(account.id, OutboxOperationKind::Copy);
    store
        .enqueue_outbox_operation(&existing)
        .expect("existing op inserts");
    let conflicting = OutboxOperation {
        id: existing.id,
        ..outbox_op(account.id, OutboxOperationKind::Copy)
    };
    let copied_id = Uuid::new_v4();

    let result =
        store.copy_message_to_folder_with_outbox(message.id, copied_id, archive.id, &[conflicting]);
    assert!(result.is_err(), "conflicting outbox id must fail");
    assert!(
        store.message_envelope(copied_id).is_err(),
        "copied message row must roll back"
    );
    assert!(
        store
            .search_messages("unambiguous")
            .expect("search runs")
            .iter()
            .all(|id| *id == message.id),
        "copied search index row must roll back"
    );
    let pending = store
        .list_pending_outbox_operations(10)
        .expect("outbox lists");
    assert_eq!(pending.len(), 1);
}

#[test]
fn flags_with_outbox_conflict_rolls_back_local_flags_and_labels() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, inbox, _) = seed(&store);
    let message = message(account.id, inbox.id, "flags");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    let existing = outbox_op(account.id, OutboxOperationKind::SetFlags);
    store
        .enqueue_outbox_operation(&existing)
        .expect("existing op inserts");
    let conflicting = OutboxOperation {
        id: existing.id,
        ..outbox_op(account.id, OutboxOperationKind::SetFlags)
    };

    let result = store.update_message_state_with_outbox(
        message.id,
        None,
        Some(true),
        Some(true),
        Some(true),
        Some(&["rolled".to_owned()]),
        &[conflicting],
    );
    assert!(result.is_err(), "conflicting outbox id must fail");
    let envelope = store.message_envelope(message.id).expect("message reads");
    assert!(!envelope.seen && !envelope.flagged && !envelope.pinned);
    assert!(
        store
            .message_labels(message.id)
            .expect("labels read")
            .is_empty()
    );
    let pending = store
        .list_pending_outbox_operations(10)
        .expect("outbox lists");
    assert_eq!(pending.len(), 1);
}

#[test]
fn copy_inherits_full_search_index_and_survives_source_delete() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let db_path = temp_dir.path().join("mailbox.sqlite");
    let copied_id = Uuid::new_v4();
    {
        let store = MailboxStore::open(&db_path).expect("store opens");
        let (account, inbox, archive) = seed(&store);
        let message = message(account.id, inbox.id, "quarterly report");
        store
            .insert_message_envelope(&message)
            .expect("message inserts");
        store
            .insert_attachment_metadata(
                message.id,
                "invoice.pdf",
                "application/pdf",
                "blob://shared/invoice.pdf",
                false,
                None,
                10,
            )
            .expect("attachment inserts");
        store
            .index_message_content(
                message.id,
                "Alice <alice@example.com>",
                "bob@example.com carol@example.com",
                "quarterly report",
                "confidential ledger reconciliation details",
                "invoice.pdf",
            )
            .expect("index inserts");
        store
            .copy_message_to_folder(message.id, copied_id, archive.id)
            .expect("copy inherits index");
        store.delete_message(message.id).expect("source deletes");
    }
    // 重启后：深层正文词、收件人、附件名都可搜到复制件。
    let store = MailboxStore::open(&db_path).expect("store reopens");
    for term in ["reconciliation", "carol@example.com", "invoice.pdf"] {
        let hits = store.search_messages(term).expect("search runs");
        assert_eq!(hits, vec![copied_id], "term {term} must hit the copy only");
    }
}

#[test]
fn copy_without_source_index_builds_envelope_fallback() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, inbox, archive) = seed(&store);
    let message = message(account.id, inbox.id, "unindexed subject needle");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    let copied_id = Uuid::new_v4();
    store
        .copy_message_to_folder(message.id, copied_id, archive.id)
        .expect("copy builds fallback index");
    let hits = store.search_messages("needle").expect("search runs");
    assert_eq!(hits, vec![copied_id]);
}
