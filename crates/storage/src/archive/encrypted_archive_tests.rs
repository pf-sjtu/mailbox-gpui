use super::*;
use mailbox_core::{AppConfig, AppResult, CredentialKind, CredentialTarget};

struct FixtureCredential(Option<&'static str>);

impl SecretStore for FixtureCredential {
    fn set_secret(&self, _target: &CredentialTarget, _secret: &str) -> AppResult<()> {
        unreachable!("备份只读凭据")
    }

    fn get_secret(&self, target: &CredentialTarget) -> AppResult<Option<String>> {
        assert_eq!(target.kind(), CredentialKind::DbPassphrase);
        Ok(self.0.map(str::to_owned))
    }

    fn delete_secret(&self, _target: &CredentialTarget) -> AppResult<bool> {
        unreachable!("备份只读凭据")
    }
}

#[test]
fn encrypted_backup_with_wal_reopens_after_restore_and_requires_its_key() {
    const KEY: &str = "encrypted-archive-test-only";
    let workspace = tempfile::tempdir().unwrap();
    let source = workspace.path().join("source");
    let backup = workspace.path().join("backup");
    let restored = workspace.path().join("restored");
    let paths = AppPaths::from_config_dir(&source);
    let mut config = AppConfig::default();
    config.database_encryption.enabled = true;
    config.save_to_paths(&paths).unwrap();
    let store = MailboxStore::open_encrypted(paths.database_file(), KEY).unwrap();
    let message_id = uuid::Uuid::new_v4();
    let message = b"synthetic encrypted archive body";
    let blobs =
        crate::BlobStore::open_with_key(paths.blob_dir(), crate::derive_blob_key(KEY)).unwrap();
    let body_ref = blobs.put_message_body(message_id, message).unwrap();
    store.conn.execute_batch(
        "INSERT INTO accounts (id, email, display_name, protocol, auth_type, status)
         VALUES ('encrypted', 'archive@example.test', 'Archive', 'ImapSmtp', 'Password', 'active');
         INSERT INTO folders (id, account_id, name, path) VALUES ('inbox', 'encrypted', 'Inbox', 'INBOX');",
    ).unwrap();
    store.conn.execute(
        "INSERT INTO messages(id, account_id, folder_id, from_address, subject, snippet, body_ref)
         VALUES (?1, 'encrypted', 'inbox', 'archive@example.test', '', '', ?2)",
        (message_id.to_string(), &body_ref),
    ).unwrap();
    let credentials = FixtureCredential(Some(KEY));

    capture_backup(&source, &backup, &credentials).unwrap();
    assert!(verify_backup(&backup, &FixtureCredential(None)).is_err());
    assert!(verify_backup(&backup, &FixtureCredential(Some("wrong-key"))).is_err());
    let manifest = verify_backup(&backup, &credentials).unwrap();
    assert!(manifest.database_encrypted);
    assert_eq!(manifest.referenced_blobs, 1);
    assert!(manifest.files.contains_key(WAL));
    assert!(!MailboxStore::looks_like_plaintext_sqlite(
        backup.join(DATABASE)
    ));

    restore_verified_files(&backup, &restored, &manifest.files).unwrap();
    let restored_db = MailboxStore::open_read_only_encrypted(restored.join(DATABASE), KEY).unwrap();
    let restored_rows: u64 = restored_db
        .conn
        .query_row(
            "SELECT COUNT(*) FROM accounts WHERE id='encrypted'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(restored_rows, 1);
    let restored_blobs =
        crate::BlobStore::open_decrypting(restored.join("blobs"), crate::derive_blob_key(KEY))
            .unwrap();
    assert_eq!(restored_blobs.read(&body_ref).unwrap(), message);
    assert!(restored.join(RESTORE_COMPLETE).exists());
}
