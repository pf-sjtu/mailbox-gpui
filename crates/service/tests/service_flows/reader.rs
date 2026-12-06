use super::{account, folder, isolated_profile, message, request};
use mailbox_core::{AppConfig, ProtocolKind, SpecialUse};
use mailbox_service::{maintenance, sync_commands};
use mailbox_storage::{BlobStore, MailboxStore};
use serde_json::json;
use std::fs;
use uuid::Uuid;

const MIME: &[u8] = b"From: sender@example.test\r\nSubject: cached sample\r\nMessage-ID: <sample@example.test>\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=fixture\r\n\r\n--fixture\r\nContent-Type: text/plain\r\n\r\nCached appointment\r\n--fixture\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=sample.bin\r\nContent-Transfer-Encoding: base64\r\n\r\nAQID\r\n--fixture--\r\n";

async fn assert_cached_attachment(id: Uuid, index: usize, downloads: &std::path::Path) {
    use sync_commands::attachment::{
        message_attachment_bytes, message_attachment_get, message_attachment_save,
    };

    let selection = Some(index);
    let part = |index| {
        request(json!({
            "message_id": id, "filename": "sample.bin", "attachment_index": index
        }))
    };
    let encoded = message_attachment_get(part(None)).await.unwrap();
    assert_eq!(encoded.content_base64, "AQID");
    let binary = message_attachment_bytes(part(selection)).await.unwrap();
    assert_eq!(binary.bytes, [1, 2, 3]);
    assert_eq!(binary.content_type, "application/octet-stream");
    let first = message_attachment_save(part(selection)).await.unwrap();
    let second = message_attachment_save(part(selection)).await.unwrap();
    assert_ne!(first.path, second.path);
    for output in [first, second] {
        let path = std::path::PathBuf::from(output.path);
        assert!(path.starts_with(downloads));
        assert_eq!(fs::read(path).unwrap(), [1, 2, 3]);
    }
    let result = message_attachment_save(request(json!({
        "message_id": id, "filename": "sample.bin", "attachment_index": index,
        "remote_attachment_id": "fixture-invalid-dual-selector"
    })))
    .await;
    assert!(
        matches!(result, Err(mailbox_core::AppError::Validation { code, .. }) if code == "ATTACHMENT_SELECTOR_INVALID")
    );
}

#[tokio::test]
async fn cached_reader_exports_mime_and_attachment_without_marking_read() {
    let Some(paths) =
        isolated_profile("reader::cached_reader_exports_mime_and_attachment_without_marking_read")
    else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "reader@example.test", ProtocolKind::Pop3Smtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let id = message(&store, &inbox, "cached sample", 42);
    let pending = message(&store, &inbox, "without cache", 41);
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    let reference = blobs.put_message_body(id, MIME).unwrap();
    store.set_message_body_ref(id, &reference).unwrap();
    let reader = sync_commands::message_open_reader(request(json!({"message_id": id})))
        .await
        .unwrap();
    let sync_commands::ReaderBodyResult::Body { body } = reader else {
        panic!("complete cache must open in full");
    };
    assert!(body.text.contains("Cached appointment"));
    assert!(!body.downloaded);
    assert_eq!(body.attachments[0].filename, "sample.bin");
    let again = sync_commands::message_get_body(request(json!({"message_id": id})))
        .await
        .unwrap();
    assert_eq!(again.text, body.text);
    let header = sync_commands::source::message_source(request(json!({"message_id": id})))
        .await
        .unwrap();
    assert_eq!(header.status, "complete");
    assert_eq!(
        header.rfc_message_id.as_deref(),
        Some("sample@example.test")
    );
    assert!(!header.headers.unwrap().contains("Cached appointment"));
    let missing = sync_commands::source::message_source(request(json!({"message_id": pending})))
        .await
        .unwrap();
    assert_eq!(missing.status, "missing");

    let downloads = paths
        .config_dir()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("Downloads");
    fs::create_dir(&downloads).unwrap();
    assert_cached_attachment(id, body.attachments[0].attachment_index, &downloads).await;
    let exported = sync_commands::source::message_source(request(json!({
        "message_id": id, "export_filename": "fixture.eml"
    })))
    .await
    .unwrap();
    let file = std::path::PathBuf::from(exported.export_path.unwrap());
    assert!(file.starts_with(&downloads));
    assert_eq!(fs::read(file).unwrap(), MIME);
    assert!(!store.message_envelope(id).unwrap().seen);
}

#[tokio::test]
async fn maintenance_removes_aged_local_junk_and_preserves_shared_body() {
    let Some(paths) =
        isolated_profile("reader::maintenance_removes_aged_local_junk_and_preserves_shared_body")
    else {
        return;
    };
    let mut config = AppConfig::default();
    config.storage.junk_retention_days = 1;
    config.storage.trash_retention_days = 1;
    config.storage.body_cache_max_bytes = 0;
    config.save_to_paths(&paths).unwrap();
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "maintenance@example.test", ProtocolKind::Pop3Smtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let junk = folder(&store, &owner, "Junk", Some(SpecialUse::Junk), None);
    let trash = folder(&store, &owner, "Trash", Some(SpecialUse::Trash), None);
    let now = chrono::Utc::now().timestamp();
    let keep = message(&store, &inbox, "remaining message", now);
    let aged = message(&store, &junk, "old junk", now - 172_800);
    let removed = message(&store, &trash, "old trash", now - 172_800);
    let recent = message(&store, &junk, "recent junk", now);
    store
        .set_message_created_at(aged, "2000-01-01 00:00:00")
        .unwrap();
    store
        .set_message_created_at(removed, "2000-01-01 00:00:00")
        .unwrap();
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    let shared = blobs.put_message_body(keep, MIME).unwrap();
    let exclusive = blobs.put_message_body(removed, b"old body").unwrap();
    store.set_message_body_ref(keep, &shared).unwrap();
    store.set_message_body_ref(aged, &shared).unwrap();
    store.set_message_body_ref(removed, &exclusive).unwrap();
    let report = maintenance::storage_maintenance_run().await.unwrap();
    assert_eq!((report.junk_deleted, report.trash_deleted), (1, 1));
    assert!(store.message_envelope(aged).is_err());
    assert!(store.message_envelope(removed).is_err());
    assert!(store.message_envelope(recent).is_ok());
    assert!(paths.blob_dir().join(shared).is_file());
    assert!(!paths.blob_dir().join(exclusive).exists());
    let usage = maintenance::storage_usage(Some(Uuid::new_v4()))
        .await
        .unwrap();
    assert_eq!(
        (
            usage.message_count,
            usage.messages_with_body,
            usage.account_count
        ),
        (2, 1, 1)
    );
    assert!(usage.schema_current);
    let reused = maintenance::storage_usage(None).await.unwrap();
    assert_eq!(reused.updated_at_epoch, usage.updated_at_epoch);
    assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());
}
