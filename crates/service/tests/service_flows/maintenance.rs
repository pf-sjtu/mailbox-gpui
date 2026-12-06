use super::{account, folder, isolated_profile, message};
use mailbox_core::{AppConfig, ProtocolKind, SpecialUse};
use mailbox_service::maintenance::{storage_maintenance_run, storage_usage};
use mailbox_storage::{BlobStore, MailboxStore};
use std::{
    fs,
    time::{Duration, SystemTime},
};
use uuid::Uuid;

#[tokio::test]
async fn storage_reports_physical_usage_and_removes_only_old_orphans() {
    let Some(paths) = isolated_profile(
        "maintenance::storage_reports_physical_usage_and_removes_only_old_orphans",
    ) else {
        return;
    };
    let mut config = AppConfig::default();
    config.storage.body_cache_max_bytes = 0;
    config.save_to_paths(&paths).unwrap();
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "storage-usage@example.test", ProtocolKind::Pop3Smtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let saved = message(&store, &inbox, "Saved content", 100);
    message(&store, &inbox, "Envelope only", 120);
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    let body = blobs.put_message_body(saved, b"kept").unwrap();
    store.set_message_body_ref(saved, &body).unwrap();
    let orphan = blobs.put_message_body(Uuid::new_v4(), b"orphan").unwrap();
    let recent = blobs.put_message_body(Uuid::new_v4(), b"recent").unwrap();
    for old in [&body, &orphan] {
        let file = fs::OpenOptions::new()
            .write(true)
            .open(blobs.root().join(old))
            .unwrap();
        file.set_times(
            fs::FileTimes::new().set_modified(SystemTime::now() - Duration::from_hours(48)),
        )
        .unwrap();
    }

    let usage = storage_usage(Some(Uuid::new_v4())).await.unwrap();
    assert!(usage.schema_current);
    assert!(usage.database_bytes > 0);
    assert_eq!(
        (
            usage.message_count,
            usage.messages_with_body,
            usage.account_count
        ),
        (2, 1, 1)
    );
    assert_eq!((usage.blobs_file_count, usage.blobs_bytes), (3, 16));
    let cached = storage_usage(None).await.unwrap();
    assert_eq!(cached.blobs_bytes, usage.blobs_bytes);
    assert_eq!(cached.updated_at_epoch, usage.updated_at_epoch);

    let result = storage_maintenance_run().await.unwrap();
    assert!(result.wal_checkpoint_ok);
    assert_eq!(result.orphan_deleted, 1);
    assert_eq!((result.junk_deleted, result.trash_deleted), (0, 0));
    assert!(!blobs.root().join(orphan).exists());
    assert_eq!(blobs.read(&body).unwrap(), b"kept");
    assert_eq!(blobs.read(&recent).unwrap(), b"recent");
    assert_eq!(store.message_count().unwrap(), 2);
}
