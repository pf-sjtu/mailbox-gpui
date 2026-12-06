use super::*;

#[test]
fn backup_refuses_mismatched_fts_rows_before_publishing() {
    let work = tempfile::tempdir().unwrap();
    let active = work.path().join("active");
    fs::create_dir(&active).unwrap();
    let store = MailboxStore::open(active.join(DATABASE)).unwrap();
    store
        .conn
        .execute(
            "INSERT INTO search_index(message_id, subject) VALUES ('missing-message', 'fixture')",
            [],
        )
        .unwrap();
    drop(store);

    let backup = work.path().join("backup");
    let error = capture_backup(&active, &backup, &AppSecretStore).unwrap_err();
    assert!(error.contains("FTS"));
    assert!(!backup.join(BACKUP_COMPLETE).exists());
}

#[test]
fn validates_wal_snapshot_respects_instance_lock_and_detects_tampering() {
    let work = tempfile::tempdir().unwrap();
    let active = work.path().join("active");
    let backup = work.path().join("backup");
    let restore = work.path().join("restore");
    fs::create_dir(&active).unwrap();
    let paths = AppPaths::from_config_dir(&active);
    let blobs = paths.blob_dir();
    fs::create_dir(&blobs).unwrap();
    fs::write(blobs.join("shared"), b"message").unwrap();
    fs::write(blobs.join("attachment"), b"attachment").unwrap();
    let store = MailboxStore::open(paths.database_file()).unwrap();
    store.conn.execute_batch(
        "INSERT INTO accounts (id, email, display_name, protocol, auth_type, status)
         VALUES ('a', 'a@example.com', 'a', 'ImapSmtp', 'Password', 'active');
         INSERT INTO folders (id, account_id, name, path) VALUES ('f', 'a', 'Drafts', 'Drafts');
         INSERT INTO messages (id, account_id, folder_id, from_address, subject, snippet, body_ref) VALUES
           ('one', 'a', 'f', 'a@example.com', '', '', 'shared'),
           ('two', 'a', 'f', 'a@example.com', '', '', 'shared');
         INSERT INTO attachments (message_id, filename, mime_type, blob_ref, size)
           VALUES ('one', 'sample.txt', 'text/plain', 'attachment', 10);
         INSERT INTO scheduled_sends (id, account_id, draft_message_id, scheduled_at_epoch_secs, status)
           VALUES ('scheduled', 'a', 'one', 1000, 'pending');"
    ).unwrap();

    let lock = File::create(active.join("runtime.lock")).unwrap();
    lock.try_lock().unwrap();
    assert!(lock_backup_source(&active).is_err());
    assert!(!backup.exists());
    drop(lock);

    // 保持测试连接打开但不再写入，模拟退出后遗留的未 checkpoint WAL。
    assert!(active.join(WAL).exists());
    let _guard = lock_backup_source(&active).unwrap();
    capture_backup(&active, &backup, &AppSecretStore).unwrap();
    let manifest = verify_backup(&backup, &AppSecretStore).unwrap();
    assert_eq!(manifest.referenced_blobs, 2);
    assert!(manifest.files.contains_key(WAL));
    assert!(capture_backup(&active, &backup, &AppSecretStore).is_err());
    restore_verified_files(&backup, &restore, &manifest.files).unwrap();
    assert!(restore.join(DATABASE).exists());
    assert!(restore.join(RESTORE_COMPLETE).exists());
    assert!(restore_verified_files(&backup, &restore, &manifest.files).is_err());
    assert_eq!(fs::read(restore.join("blobs/shared")).unwrap(), b"message");

    fs::write(backup.join("blobs/shared"), b"mEssage").unwrap();
    assert!(verify_storage_backup(&backup).is_err());
    assert_eq!(fs::read(active.join("blobs/shared")).unwrap(), b"message");
}
