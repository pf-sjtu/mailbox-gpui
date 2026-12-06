//! IMAP UID 映射与同步状态测试。

#[path = "support/legacy_search.rs"]
mod legacy_search;

use mailbox_core::{
    Account, AccountStatus, AuthType, EmailAddress, Folder, ImapFolderState, ImapMessageUid,
    MessageEnvelope, ProtocolKind, SpecialUse,
};
use mailbox_storage::{ImapEnvelopeIngest, MailboxStore};
use uuid::Uuid;
#[path = "imap_sync/local_archive.rs"]
mod local_archive;
#[path = "imap_sync/wire_size.rs"]
mod wire_size;

#[test]
fn remote_attachment_publication_checks_latest_mapping_before_rename() {
    let fixture = tempfile::tempdir().expect("fixture");
    let db_path = fixture.path().join("mailbox.sqlite");
    let store = MailboxStore::open(&db_path).unwrap();
    let (account, folder, message) = seed_account_folder_message(&store);
    let state = ImapFolderState {
        folder_id: folder.id,
        uid_validity: Some(9),
        uid_next: Some(3),
        highest_modseq: None,
        cursor_json: "{}".into(),
        error_json: None,
    };
    store.upsert_imap_folder_state(account.id, &state).unwrap();
    let fetched = ImapMessageUid {
        account_id: account.id,
        folder_id: folder.id,
        message_id: message.id,
        uid_validity: 9,
        uid: 1,
    };
    store.upsert_imap_message_uid(&fetched).unwrap();
    let writer = MailboxStore::open(&db_path).unwrap();
    let current = ImapMessageUid {
        uid: 2,
        ..fetched.clone()
    };
    writer.upsert_imap_message_uid(&current).unwrap();

    let staged = tempfile::NamedTempFile::new_in(fixture.path()).unwrap();
    let staged_path = staged.path().to_owned();
    let output = fixture.path().join("stale.dat");
    let rejected = store.publish_imap_attachment(&fetched, &folder.path, || {
        staged.persist_noclobber(&output).map(|_| ()).unwrap();
        Ok(())
    });
    assert!(
        matches!(rejected, Err(mailbox_core::AppError::Validation { code, .. }) if code == "ATTACHMENT_REMOTE_CHANGED")
    );
    assert!(!output.exists());
    assert!(!staged_path.exists());
    assert!(
        store
            .publish_imap_attachment(&current, "wrong path", || Ok(()))
            .is_err()
    );
    assert_eq!(
        store
            .publish_imap_attachment(&current, &folder.path, || Ok(42))
            .unwrap(),
        42
    );
}

#[test]
fn migrating_schema_47_preserves_imap_uid_and_leaves_unknown_size() {
    let dir = tempfile::tempdir().expect("fixture directory");
    let path = dir.path().join("mailbox.sqlite");
    let store = MailboxStore::open(&path).expect("store");
    let (account, folder, message) = seed_account_folder_message(&store);
    let mapping = ImapMessageUid {
        account_id: account.id,
        folder_id: folder.id,
        message_id: message.id,
        uid_validity: 9,
        uid: 7,
    };
    store.upsert_imap_message_uid(&mapping).expect("seed UID");
    drop(store);
    legacy_search::rewrite(&path, 47);
    {
        let conn = rusqlite::Connection::open(&path).expect("fixture connection");
        conn.execute_batch(
            "ALTER TABLE imap_message_uids DROP COLUMN rfc822_size;
                            DELETE FROM schema_migrations WHERE version >= 48;",
        )
        .expect("restore schema 47 layout");
    }

    let store = MailboxStore::open(&path).expect("migrate database");
    assert_eq!(
        store.schema_version().unwrap(),
        mailbox_storage::SCHEMA_VERSION
    );
    assert_eq!(
        store.imap_uid_by_message_id(message.id).unwrap(),
        Some(mapping)
    );
    assert_eq!(store.imap_message_wire_size(message.id).unwrap(), None);
}

#[test]
fn imap_envelope_commit_keeps_size_with_only_the_verified_uid_mapping() {
    let store = MailboxStore::open(":memory:").expect("store");
    let (account, folder, existing) = seed_account_folder_message(&store);
    let incoming = message(account.id, folder.id, "Sized remote mail");
    let state = ImapFolderState {
        folder_id: folder.id,
        uid_validity: Some(42),
        uid_next: Some(9),
        highest_modseq: None,
        cursor_json: "{}".into(),
        error_json: None,
    };
    let mapping = ImapMessageUid {
        account_id: account.id,
        folder_id: folder.id,
        message_id: incoming.id,
        uid_validity: 42,
        uid: 8,
    };
    let size = (1_u64 << 32) + 12;
    store
        .commit_sized_imap_envelope_batch(
            account.id,
            &state,
            &[ImapEnvelopeIngest {
                envelope: incoming,
                mapping: mapping.clone(),
                wire_size: Some(size),
            }],
            false,
            None,
        )
        .expect("sized envelope sync");
    assert_eq!(
        store.imap_message_wire_size(mapping.message_id).unwrap(),
        Some(size)
    );
    assert_eq!(store.imap_message_wire_size(existing.id).unwrap(), None);

    store.upsert_imap_message_uid(&mapping).unwrap();
    assert_eq!(
        store.imap_message_wire_size(mapping.message_id).unwrap(),
        Some(size)
    );
    store
        .upsert_imap_message_uid(&ImapMessageUid {
            uid: 9,
            ..mapping.clone()
        })
        .unwrap();
    assert_eq!(
        store.imap_message_wire_size(mapping.message_id).unwrap(),
        None
    );
}

#[test]
fn custom_folder_with_null_special_use_syncs_without_notification() {
    let store = MailboxStore::open(":memory:").expect("store");
    let (account, _, _) = seed_account_folder_message(&store);
    let folder = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Custom".into(),
        path: "Custom".into(),
        special_use: None,
        subscribed: true,
        parent_id: None,
    };
    store.insert_folder(&folder).expect("custom folder");
    let state = ImapFolderState {
        folder_id: folder.id,
        uid_validity: Some(1),
        uid_next: Some(1),
        highest_modseq: None,
        cursor_json: "{}".into(),
        error_json: None,
    };
    store
        .commit_imap_envelope_batch_with_delivery_if_cursor(account.id, &state, &[], false, None)
        .expect("empty custom folder sync");
    let incoming = message(account.id, folder.id, "Custom arrival");
    store
        .insert_message_envelope_with_delivery(&incoming, true)
        .expect("custom arrival");
    assert!(
        store
            .list_pending_notification_intents(10)
            .expect("intents")
            .is_empty()
    );
}

#[test]
fn stores_folder_sync_cursor_and_uid_state() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, folder, _) = seed_account_folder_message(&store);
    let state = ImapFolderState {
        folder_id: folder.id,
        uid_validity: Some(42),
        uid_next: Some(101),
        highest_modseq: Some(9001),
        cursor_json: r#"{"last_uid":100}"#.to_owned(),
        error_json: None,
    };

    store
        .upsert_imap_folder_state(account.id, &state)
        .expect("imap folder state upserts");

    assert_eq!(
        store
            .imap_folder_state(account.id, folder.id)
            .expect("imap folder state reads"),
        Some(state)
    );
}

#[test]
fn maps_imap_uid_to_local_message_and_back() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, folder, message) = seed_account_folder_message(&store);
    let mapping = ImapMessageUid {
        account_id: account.id,
        folder_id: folder.id,
        message_id: message.id,
        uid_validity: 7,
        uid: 123,
    };

    store
        .upsert_imap_message_uid(&mapping)
        .expect("imap uid mapping upserts");

    assert_eq!(
        store
            .message_id_by_imap_uid(account.id, folder.id, 7, 123)
            .expect("message id lookup succeeds"),
        Some(message.id)
    );
    assert_eq!(
        store
            .message_id_by_imap_uid(account.id, folder.id, 8, 123)
            .expect("uidvalidity mismatch lookup succeeds"),
        None
    );
    assert_eq!(
        store
            .imap_uid_by_message_id(message.id)
            .expect("imap uid lookup succeeds"),
        Some(mapping)
    );
}

#[test]
fn deletes_imap_uid_mapping_by_message_id() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, folder, message) = seed_account_folder_message(&store);
    let mapping = ImapMessageUid {
        account_id: account.id,
        folder_id: folder.id,
        message_id: message.id,
        uid_validity: 7,
        uid: 123,
    };
    store
        .upsert_imap_message_uid(&mapping)
        .expect("imap uid mapping upserts");

    store
        .delete_imap_message_uid(message.id)
        .expect("imap uid mapping deletes");

    assert_eq!(
        store
            .imap_uid_by_message_id(message.id)
            .expect("imap uid lookup succeeds"),
        None
    );
    assert_eq!(
        store
            .message_id_by_imap_uid(account.id, folder.id, 7, 123)
            .expect("message id lookup succeeds"),
        None
    );
}

#[test]
fn lists_imap_uids_by_folder_and_updates_cached_flags() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, folder, message) = seed_account_folder_message(&store);
    let mapping = ImapMessageUid {
        account_id: account.id,
        folder_id: folder.id,
        message_id: message.id,
        uid_validity: 7,
        uid: 123,
    };
    store
        .upsert_imap_message_uid(&mapping)
        .expect("imap uid mapping upserts");

    assert_eq!(
        store
            .imap_uids_by_folder(account.id, folder.id, 7)
            .expect("folder uid mappings list"),
        vec![mapping]
    );

    store
        .update_message_flags(message.id, Some(true), Some(true))
        .expect("flags update");
    assert_eq!(
        store
            .list_message_envelopes_by_folder(folder.id, 10, 0)
            .expect("messages list")
            .pop()
            .map(|message| (message.seen, message.flagged)),
        Some((true, true))
    );
}

#[test]
fn imap_envelope_commit_persists_new_inbox_notification_intent_atomically() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, folder, _) = seed_account_folder_message(&store);
    let incoming = message(account.id, folder.id, "new inbound");
    let mapping = ImapMessageUid {
        account_id: account.id,
        folder_id: folder.id,
        message_id: incoming.id,
        uid_validity: 7,
        uid: 124,
    };
    let state = ImapFolderState {
        folder_id: folder.id,
        uid_validity: Some(7),
        uid_next: Some(125),
        highest_modseq: None,
        cursor_json: r#"{"last_uid":124}"#.to_owned(),
        error_json: None,
    };

    store
        .commit_imap_envelope_batch_with_delivery(
            account.id,
            &state,
            &[(incoming.clone(), mapping)],
            true,
        )
        .expect("commit succeeds");
    let intents = store
        .list_pending_notification_intents(10)
        .expect("intent reads");
    assert_eq!(intents.len(), 1);
    assert_eq!(intents[0].notification.message_id, incoming.id);
}

#[test]
fn imap_envelope_commit_with_stale_cursor_is_rejected_without_writing_rows_or_intents() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, folder, _) = seed_account_folder_message(&store);
    let expected = ImapFolderState {
        folder_id: folder.id,
        uid_validity: Some(7),
        uid_next: Some(10),
        highest_modseq: None,
        cursor_json: r#"{"last_uid":9}"#.to_owned(),
        error_json: None,
    };
    store
        .upsert_imap_folder_state(account.id, &expected)
        .expect("state seeds");
    let incoming = message(account.id, folder.id, "must not persist");
    let mapping = ImapMessageUid {
        account_id: account.id,
        folder_id: folder.id,
        message_id: incoming.id,
        uid_validity: 7,
        uid: 10,
    };
    let proposed = ImapFolderState {
        uid_next: Some(11),
        cursor_json: r#"{"last_uid":10}"#.to_owned(),
        ..expected.clone()
    };
    let stale = ImapFolderState {
        cursor_json: r#"{"last_uid":8}"#.to_owned(),
        ..expected
    };

    let error = store
        .commit_imap_envelope_batch_with_delivery_if_cursor(
            account.id,
            &proposed,
            &[(incoming.clone(), mapping)],
            true,
            Some(&stale),
        )
        .expect_err("stale cursor rejects transaction");
    assert!(error.to_string().contains("SYNC_CURSOR_CONFLICT"));
    assert!(store.message_envelope(incoming.id).is_err());
    assert!(
        store
            .list_pending_notification_intents(10)
            .expect("intents list")
            .is_empty()
    );
}

fn seed_account_folder_message(store: &MailboxStore) -> (Account, Folder, MessageEnvelope) {
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let folder = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Inbox".to_owned(),
        path: "INBOX".to_owned(),
        special_use: Some(SpecialUse::Inbox),
        subscribed: true,
        parent_id: None,
    };
    let message = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account.id,
        folder_id: folder.id,
        from: EmailAddress {
            display_name: Some("Alice".to_owned()),
            address: "alice@example.com".to_owned(),
        },
        subject: "Hello".to_owned(),
        snippet: "snippet".to_owned(),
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
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&folder).expect("folder inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    (account, folder, message)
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
        snippet: "snippet".to_owned(),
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
