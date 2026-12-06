//! 邮件组织本地状态测试。

#[path = "support/legacy_search.rs"]
mod legacy_search;

use mailbox_core::{
    Account, AccountStatus, AuthType, EmailAddress, Folder, MessageEnvelope, ProtocolKind,
    SpecialUse, compute_thread_id,
};
use mailbox_storage::MailboxStore;
use uuid::Uuid;

#[test]
fn moves_and_copies_messages_between_folders_locally() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, inbox, archive) = seed_account_and_folders(&store);
    let mut message = message(account.id, inbox.id, "move me");
    message.date_epoch = Some(1_700_000_000);
    let copied_id = Uuid::new_v4();
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    store
        .insert_attachment_metadata(
            message.id,
            "invoice.pdf",
            "application/pdf",
            "blob://shared/invoice.pdf",
            true,
            Some("<invoice@example.com>"),
            123,
        )
        .expect("attachment metadata inserts");
    store
        .replace_message_labels(message.id, &["project".to_owned(), "urgent".to_owned()])
        .expect("labels insert");

    store
        .copy_message_to_folder(message.id, copied_id, archive.id)
        .expect("message copies");
    let source_attachments = store
        .list_message_attachments(message.id)
        .expect("source attachments list");
    assert_eq!(source_attachments.len(), 1);
    assert_eq!(source_attachments[0].filename, "invoice.pdf");
    assert_eq!(source_attachments[0].mime_type, "application/pdf");
    assert_eq!(source_attachments[0].blob_ref, "blob://shared/invoice.pdf");
    assert_eq!(
        source_attachments,
        store
            .list_message_attachments(copied_id)
            .expect("copied attachments list")
    );
    let source_labels = store
        .message_labels(message.id)
        .expect("source labels read");
    assert_eq!(source_labels, vec!["project", "urgent"]);
    assert_eq!(
        source_labels,
        store.message_labels(copied_id).expect("copied labels read")
    );
    assert_eq!(
        store
            .message_envelope(copied_id)
            .expect("copied message reads")
            .date_epoch,
        message.date_epoch
    );
    store
        .move_message_to_folder(message.id, archive.id)
        .expect("message moves");

    let archive_messages = store
        .list_message_envelopes_by_folder(archive.id, 10, 0)
        .expect("archive lists");
    assert_eq!(archive_messages.len(), 2);
    assert!(archive_messages.iter().any(|item| item.id == message.id));
    assert!(archive_messages.iter().any(|item| item.id == copied_id));
    assert!(
        store
            .list_message_envelopes_by_folder(inbox.id, 10, 0)
            .expect("inbox lists")
            .is_empty()
    );
}

#[test]
fn updates_flags_labels_and_pinned_order() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, inbox, _) = seed_account_and_folders(&store);
    let first = message(account.id, inbox.id, "first");
    let second = message(account.id, inbox.id, "second");
    store
        .insert_message_envelope(&first)
        .expect("first inserts");
    store
        .insert_message_envelope(&second)
        .expect("second inserts");

    store
        .update_message_flags(first.id, Some(true), Some(true))
        .expect("flags update");
    store
        .update_message_pinned(first.id, true)
        .expect("pin updates");
    store
        .replace_message_labels(first.id, &["project".to_owned(), "urgent".to_owned()])
        .expect("labels update");

    let loaded = store.message_envelope(first.id).expect("message reads");
    assert!(loaded.seen);
    assert!(loaded.flagged);
    assert!(loaded.pinned);
    assert_eq!(
        store.message_labels(first.id).expect("labels read"),
        vec!["project", "urgent"]
    );

    let ordered = store
        .list_message_envelopes_by_folder(inbox.id, 10, 0)
        .expect("messages list");
    assert_eq!(ordered[0].id, first.id);
}

#[test]
fn lists_thread_summaries_across_folders() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, inbox, archive) = seed_account_and_folders(&store);
    let mut first = message(account.id, inbox.id, "Project Update");
    first.seen = true;
    first.date_epoch = Some(100);
    let mut reply = message(account.id, archive.id, "Re: Project Update");
    reply.snippet = "latest reply".to_owned();
    reply.date_epoch = Some(200);
    reply.has_attachment = true;
    reply.pinned = true;
    let unrelated = message(account.id, inbox.id, "Project Update");
    let thread_id = compute_thread_id(account.id, "Project Update", "alice@example.com");
    store
        .insert_message_envelope(&reply)
        .expect("reply inserts");
    // 后到的历史信封日期更早，不应替代会话代表邮件。
    store
        .insert_message_envelope(&first)
        .expect("first inserts");
    store
        .insert_message_envelope(&unrelated)
        .expect("unrelated inserts");

    store
        .set_message_thread(
            unrelated.id,
            compute_thread_id(account.id, "Project Update", "bob@example.com"),
        )
        .expect("unrelated retagged");

    let summaries = store
        .list_thread_summaries_by_folder(inbox.id, 10, 0)
        .expect("threads list");
    let project = summaries
        .iter()
        .find(|summary| summary.thread_id == thread_id)
        .expect("project thread exists");

    assert_eq!(project.message_count, 2);
    assert_eq!(project.unread_count, 1);
    assert_eq!(project.latest_message_id, reply.id);
    assert_eq!(project.latest_folder_id, archive.id);
    assert_eq!(project.latest_snippet, "latest reply");
    assert!(project.has_attachment);
    assert!(project.pinned);

    let messages = store
        .list_thread_messages(thread_id, 10, 0)
        .expect("thread messages list");
    assert_eq!(
        messages
            .iter()
            .map(|message| message.id)
            .collect::<Vec<_>>(),
        vec![first.id, reply.id]
    );
}

#[test]
fn migration_keeps_historical_thread_identity_for_new_envelopes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("mailbox.sqlite");
    let store = MailboxStore::open(&path).expect("storage opens");
    let (account, inbox, archive) = seed_account_and_folders(&store);
    let subject_thread = Uuid::new_v4();
    let rfc_thread = Uuid::new_v4();
    let mut legacy = message(account.id, inbox.id, "回复: Quarterly Update");
    legacy.thread_id = Some(subject_thread);
    let mut child = message(account.id, inbox.id, "reply with RFC headers");
    child.thread_id = Some(rfc_thread);
    child.rfc_message_id = Some("<child@example.test>".into());
    child.in_reply_to = Some("<LATE@example.test>".into());
    store.insert_message_envelopes(&[legacy, child]).unwrap();
    drop(store);

    legacy_search::rewrite(&path, 46);
    let old = rusqlite::Connection::open(&path).expect("legacy fixture");
    old.execute_batch(
        "DROP INDEX idx_messages_thread_subject;
         DROP INDEX idx_messages_thread_reply;
         ALTER TABLE messages DROP COLUMN thread_subject;
         DROP TABLE thread_reference_edges;
         DELETE FROM schema_migrations WHERE version>=47;",
    )
    .expect("remove v47 derived indexes and keys");
    drop(old);

    let store = MailboxStore::open(&path).expect("migrate v46");
    let mut reply = message(account.id, archive.id, "Fwd: quarterly update");
    reply.from.address = "Alice@Example.com".into();
    let mut parent = message(account.id, archive.id, "original RFC parent");
    parent.rfc_message_id = Some("<late@example.test>".into());
    for (new_message, expected) in [(reply, subject_thread), (parent, rfc_thread)] {
        store.insert_message_envelope(&new_message).unwrap();
        let members = store.list_thread_messages(expected, 10, 0).unwrap();
        assert_eq!(members.len(), 2);
        assert!(members.iter().any(|member| member.id == new_message.id));
    }
}

fn seed_account_and_folders(store: &MailboxStore) -> (Account, Folder, Folder) {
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
