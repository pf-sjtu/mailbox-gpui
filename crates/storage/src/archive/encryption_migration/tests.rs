use super::super::*;
use super::migrate_storage_encryption_from_offline_copy as migrate;
use mailbox_core::AppConfig;

const OLD: &str = "fixture'old-口令";
const NEW: &str = "fixture-new-口令";
const BODY: &[u8] = b"mailbox migration body mailbox migration body mailbox migration body mailbox migration body mailbox migration body";

fn create_fixture(root: &Path) -> (uuid::Uuid, String) {
    let paths = AppPaths::from_config_dir(root);
    AppConfig::default().save_to_paths(&paths).unwrap();
    let store = MailboxStore::open(paths.database_file()).unwrap();
    let account_id = uuid::Uuid::new_v4();
    let message_id = uuid::Uuid::new_v4();
    let blobs = crate::BlobStore::open(paths.blob_dir()).unwrap();
    let body_ref = blobs.put_message_body(message_id, BODY).unwrap();
    store
        .conn
        .execute(
            "INSERT INTO accounts (id, email, display_name, protocol, auth_type, status)
         VALUES (?1, 'archive@example.test', 'Archive', 'ImapSmtp', 'Password', 'active')",
            [account_id.to_string()],
        )
        .unwrap();
    store
        .conn
        .execute(
            "INSERT INTO folders (id, account_id, name, path)
         VALUES ('fixture-inbox', ?1, 'Inbox', 'INBOX')",
            [account_id.to_string()],
        )
        .unwrap();
    store.conn.execute(
        "INSERT INTO messages(id, account_id, folder_id, from_address, subject, snippet, body_ref)
         VALUES (?1, ?2, 'fixture-inbox', 'archive@example.test', 'fixture', '', ?3)",
        (message_id.to_string(), account_id.to_string(), &body_ref),
    ).unwrap();
    store
        .upsert_search_document_full(account_id, message_id, "", "migrationtoken", "")
        .unwrap();
    store
        .conn
        .execute_batch("PRAGMA user_version = 137; PRAGMA application_id = 83;")
        .unwrap();
    let settings_path = paths.settings_file();
    let mut settings: serde_json::Value =
        serde_json::from_slice(&fs::read(&settings_path).unwrap()).unwrap();
    settings["future_setting"] = serde_json::json!({"value": "preserve"});
    fs::write(settings_path, serde_json::to_vec(&settings).unwrap()).unwrap();
    (message_id, body_ref)
}

#[test]
fn complete_roundtrip_preserves_files_search_and_database_metadata() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("原样");
    let active = temp.path().join("active");
    fs::create_dir(&active).unwrap();
    let (message, body_ref) = create_fixture(&source);
    let original = inventory(&source, false).unwrap();
    let first = temp.path().join("加密");
    let second = temp.path().join("改密");
    let clear = temp.path().join("明文");
    for (input, output, old, next) in [
        (&source, &first, None, Some(OLD)),
        (&first, &second, Some(OLD), Some(NEW)),
        (&second, &clear, Some(NEW), None),
    ] {
        let before = inventory(input, false).unwrap();
        let (version, file_count) = migrate(input, output, &active, old, next).unwrap();
        assert_eq!(version, crate::SCHEMA_VERSION);
        assert_eq!(file_count, 3);
        assert_eq!(inventory(input, false).unwrap(), before);
        assert!(output.join(BACKUP_COMPLETE).exists());

        let paths = AppPaths::from_config_dir(output);
        let (store, blobs) = if let Some(key) = next {
            assert!(!MailboxStore::looks_like_plaintext_sqlite(
                paths.database_file()
            ));
            assert!(
                MailboxStore::verify_encrypted_database(paths.database_file(), "wrong-key")
                    .is_err()
            );
            (
                MailboxStore::open_read_only_encrypted(paths.database_file(), key).unwrap(),
                crate::BlobStore::open_decrypting(paths.blob_dir(), crate::derive_blob_key(key))
                    .unwrap(),
            )
        } else {
            assert!(MailboxStore::looks_like_plaintext_sqlite(
                paths.database_file()
            ));
            (
                MailboxStore::open_read_only(paths.database_file()).unwrap(),
                crate::BlobStore::open(paths.blob_dir()).unwrap(),
            )
        };
        assert_eq!(
            store.search_messages("migrationtoken").unwrap(),
            vec![message]
        );
        assert_eq!(
            store
                .conn
                .pragma_query_value(None, "application_id", |row| row.get::<_, u32>(0))
                .unwrap(),
            83
        );
        assert_eq!(
            store
                .conn
                .pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))
                .unwrap(),
            137
        );
        assert_eq!(blobs.read(&body_ref).unwrap(), BODY);
        assert_eq!(
            crate::BlobStore::encryption_inventory(&paths.blob_dir()).unwrap(),
            if next.is_some() { (0, 1) } else { (1, 0) }
        );
        let settings: serde_json::Value =
            serde_json::from_slice(&fs::read(paths.settings_file()).unwrap()).unwrap();
        assert_eq!(settings["future_setting"]["value"], "preserve");
        assert_eq!(settings["database_encryption"]["enabled"], next.is_some());
    }
    assert_eq!(inventory(&source, false).unwrap(), original);
    assert!(MailboxStore::verify_encrypted_database(second.join(DATABASE), OLD).is_err());
}

#[test]
fn wrong_key_and_active_destination_cannot_publish_a_backup() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("source");
    let active = temp.path().join("active");
    fs::create_dir(&active).unwrap();
    let (_, body_ref) = create_fixture(&source);
    let encrypted = temp.path().join("encrypted");
    migrate(&source, &encrypted, &active, None, Some(OLD)).unwrap();
    let before = inventory(&encrypted, false).unwrap();
    let rejected = temp.path().join("rejected");
    assert!(migrate(&encrypted, &rejected, &active, Some("wrong-key"), Some(NEW)).is_err());
    assert!(!rejected.join(BACKUP_COMPLETE).exists());
    assert!(migrate(&source, &active.join("backup"), &active, None, Some(OLD)).is_err());
    assert_eq!(inventory(&encrypted, false).unwrap(), before);
    assert!(encrypted.join("blobs").join(body_ref).is_file());
}

#[test]
fn committed_wal_is_carried_into_encrypted_backup_and_restored_with_new_key() {
    use super::restore_storage_encryption_migration as restore;
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("original");
    let snapshot = temp.path().join("offline");
    let active = temp.path().join("active");
    let encrypted = temp.path().join("encrypted");
    let restored = temp.path().join("restored");
    fs::create_dir(&active).unwrap();
    fs::create_dir(&snapshot).unwrap();
    let (message, body_ref) = create_fixture(&source);
    let writer = MailboxStore::open(source.join(DATABASE)).unwrap();
    writer
        .conn
        .execute_batch("PRAGMA wal_autocheckpoint=0;")
        .unwrap();
    writer
        .conn
        .execute(
            "UPDATE messages SET subject = 'only in WAL' WHERE id = ?1",
            [message.to_string()],
        )
        .unwrap();
    assert!(fs::metadata(source.join(WAL)).unwrap().len() > 32);
    copy_files(&source, &snapshot, &inventory(&source, false).unwrap()).unwrap();
    drop(writer);
    let before = inventory(&snapshot, false).unwrap();

    migrate(&snapshot, &encrypted, &active, None, Some(NEW)).unwrap();
    assert!(restore(&encrypted, &restored, &active, Some(OLD)).is_err());
    assert!(!restored.exists());
    restore(&encrypted, &restored, &active, Some(NEW)).unwrap();
    assert!(restored.join(RESTORE_COMPLETE).is_file());
    let db = MailboxStore::open_read_only_encrypted(restored.join(DATABASE), NEW).unwrap();
    let subject: String = db
        .conn
        .query_row("SELECT subject FROM messages", [], |row| row.get(0))
        .unwrap();
    assert_eq!(subject, "only in WAL");
    let blobs =
        crate::BlobStore::open_decrypting(restored.join("blobs"), crate::derive_blob_key(NEW))
            .unwrap();
    assert_eq!(blobs.read(&body_ref).unwrap(), BODY);
    assert_eq!(inventory(&snapshot, false).unwrap(), before);
}

#[test]
fn pending_account_onboarding_cannot_disappear_from_the_converted_profile() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("source");
    let active = temp.path().join("active");
    let destination = temp.path().join("destination");
    fs::create_dir(&active).unwrap();
    create_fixture(&source);
    let onboarding = source.join("account_onboarding");
    fs::create_dir(&onboarding).unwrap();
    fs::write(
        onboarding.join(format!("{}.json", uuid::Uuid::new_v4())),
        b"{}",
    )
    .unwrap();
    let result = migrate(&source, &destination, &active, None, Some(NEW));
    assert!(result.is_err());
    assert!(!destination.exists());
}

#[test]
fn restore_requires_blob_key_even_if_database_is_plaintext() {
    use super::{conversion::OfflineKey, restore_storage_encryption_migration as restore};
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("source");
    let active = temp.path().join("active");
    let archive = temp.path().join("archive");
    let destination = temp.path().join("destination");
    fs::create_dir(&active).unwrap();
    let (_, body) = create_fixture(&source);
    let blob_path = source.join("blobs").join(&body);
    let packed = fs::read(&blob_path).unwrap();
    let encrypted =
        crate::mappers::encrypt_blob_bytes(crate::derive_blob_key(OLD), &packed).unwrap();
    fs::write(blob_path, encrypted).unwrap();
    capture_backup(&source, &archive, &OfflineKey(None)).unwrap();
    assert!(restore(&archive, &destination, &active, None).is_err());
    assert!(!destination.exists());
    assert!(restore(&archive, &destination, &active, Some(NEW)).is_err());
    restore(&archive, &destination, &active, Some(OLD)).unwrap();
    let blobs =
        crate::BlobStore::open_decrypting(destination.join("blobs"), crate::derive_blob_key(OLD))
            .unwrap();
    assert_eq!(blobs.read(&body).unwrap(), BODY);
}

#[test]
fn missing_optional_settings_produce_a_valid_destination_configuration() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("source");
    let active = temp.path().join("active");
    let destination = temp.path().join("destination");
    fs::create_dir(&active).unwrap();
    create_fixture(&source);
    fs::remove_file(source.join(SETTINGS)).unwrap();
    migrate(&source, &destination, &active, None, Some(NEW)).unwrap();
    assert!(!source.join(SETTINGS).exists());
    let config = AppConfig::load_from_paths(&AppPaths::from_config_dir(&destination)).unwrap();
    assert!(config.database_encryption.enabled);
}
