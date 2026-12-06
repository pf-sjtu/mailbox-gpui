use super::*;
use mailbox_core::{
    Account, AccountStatus, AuthType, EmailAddress, Folder, ImapMessageUid, MessageEnvelope,
};
use mailbox_storage::{DbService, MailboxStore};

const FULL: &[u8] = b"Content-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\nContent-Type: text/plain\r\n\r\nHello\r\n--x\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=sample.bin\r\n\r\nfixture bytes\r\n--x--\r\n";
const PREVIEW: &[u8] =
    b"Date: Tue, 1 Apr 2025 10:00:00 +0000\r\nContent-Type: text/plain\r\n\r\nPreview only";

fn fixture(store: &MailboxStore) -> Uuid {
    let account = Account {
        id: Uuid::new_v4(),
        email: "reader@example.test".into(),
        display_name: "fixture".into(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let folder = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Inbox".into(),
        path: "INBOX".into(),
        special_use: Some(SpecialUse::Inbox),
        subscribed: true,
        parent_id: None,
    };
    let message = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account.id,
        folder_id: folder.id,
        from: EmailAddress {
            display_name: None,
            address: "sender@example.test".into(),
        },
        subject: "fixture".into(),
        snippet: String::new(),
        seen: true,
        flagged: false,
        pinned: false,
        has_attachment: true,
        date_epoch: Some(7),
        thread_id: None,
        rfc_message_id: None,
        in_reply_to: None,
        snoozed_until_epoch: None,
        category_bucket: None,
        sub_kind: None,
        extracted_code: None,
        is_vip: false,
    };
    store.insert_account(&account).unwrap();
    store.insert_folder(&folder).unwrap();
    store.insert_message_envelope(&message).unwrap();
    store
        .upsert_imap_message_uid(&ImapMessageUid {
            account_id: account.id,
            folder_id: folder.id,
            message_id: message.id,
            uid_validity: 7,
            uid: 1,
        })
        .unwrap();
    message.id
}

#[tokio::test]
async fn imap_prefetch_rejects_body_and_metadata_after_mapping_changes() {
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(directory.path());
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let db = DbService::open_app(&paths).unwrap();
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    let id = fixture(&store);
    let fetched_as = store.imap_uid_by_message_id(id).unwrap().unwrap();
    store
        .upsert_imap_message_uid(&ImapMessageUid {
            uid_validity: 8,
            ..fetched_as.clone()
        })
        .unwrap();
    let outcome = persist_text_body(
        &db,
        &blobs,
        id,
        Some(fetched_as.clone()),
        &ImapTextBodyFetch {
            uid: fetched_as.uid,
            wire_size: None,
            raw: Some(PREVIEW.to_vec()),
            partial: true,
            has_attachment: false,
            error: None,
        },
    )
    .await
    .unwrap();

    assert_eq!(outcome, BodyPrefetchOutcome::Superseded);
    assert!(store.message_body_ref_state(id).unwrap().is_none());
    let envelope = store.message_envelope(id).unwrap();
    assert!(envelope.has_attachment);
    assert_eq!(envelope.date_epoch, Some(7));
    let folder = paths.blob_dir().join("messages").join(id.to_string());
    match std::fs::read_dir(folder) {
        Ok(mut files) => assert!(files.next().is_none()),
        Err(error) => assert_eq!(error.kind(), std::io::ErrorKind::NotFound),
    }
}

#[tokio::test]
async fn late_prefetch_cannot_replace_complete_blob_or_metadata() {
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(directory.path());
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let db = DbService::open_app(&paths).unwrap();
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    for partial in [true, false] {
        let id = fixture(&store);
        let body_ref = blobs.put_message_body(id, FULL).unwrap();
        store
            .set_message_body_ref_partial(id, &body_ref, false)
            .unwrap();
        let outcome = persist_text_body(
            &db,
            &blobs,
            id,
            store.imap_uid_by_message_id(id).unwrap(),
            &ImapTextBodyFetch {
                uid: 1,
                wire_size: None,
                raw: Some(PREVIEW.to_vec()),
                partial,
                has_attachment: false,
                error: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(outcome, BodyPrefetchOutcome::Superseded);
        assert_eq!(
            store.message_body_ref_state(id).unwrap(),
            Some((body_ref.clone(), false))
        );
        assert_eq!(blobs.read(&body_ref).unwrap(), FULL);
        let envelope = store.message_envelope(id).unwrap();
        assert!(envelope.has_attachment);
        assert_eq!(envelope.date_epoch, Some(7));
    }
}

#[tokio::test]
async fn earlier_preview_stays_isolated_when_complete_body_is_published() {
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(directory.path());
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let db = DbService::open_app(&paths).unwrap();
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    let id = fixture(&store);
    assert!(store.cached_imap_partial_body_ref(id).unwrap().is_none());

    let outcome = persist_text_body(
        &db,
        &blobs,
        id,
        store.imap_uid_by_message_id(id).unwrap(),
        &ImapTextBodyFetch {
            uid: 1,
            wire_size: None,
            raw: Some(PREVIEW.to_vec()),
            partial: true,
            has_attachment: true,
            error: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(outcome, BodyPrefetchOutcome::Published);
    let preview_ref = store.cached_imap_partial_body_ref(id).unwrap().unwrap();
    assert_eq!(blobs.read(&preview_ref).unwrap(), PREVIEW);
    let complete_ref = blobs.put_message_body(id, FULL).unwrap();
    store
        .set_message_body_ref_partial(id, &complete_ref, false)
        .unwrap();
    assert_ne!(complete_ref, preview_ref);
    assert!(store.cached_imap_partial_body_ref(id).unwrap().is_none());
    assert_eq!(blobs.read(&complete_ref).unwrap(), FULL);
    assert_eq!(blobs.read(&preview_ref).unwrap(), PREVIEW);
}
