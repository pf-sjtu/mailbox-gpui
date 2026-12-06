use super::*;
use crate::tests::{account_for_test, folder_for_test, message_for_test, profile};
use mailbox_core::SpecialUse;
use mailbox_storage::BlobStore;
use std::{ffi::OsString, fs};

fn command(name: &str, paths: &[&Path]) -> Option<i32> {
    run_cli(
        std::iter::once(OsString::from(name))
            .chain(paths.iter().map(|path| path.as_os_str().into())),
    )
}

#[tokio::test]
async fn backup_restore_preserves_mail_and_refuses_tampered_or_existing_destination() {
    let Some(paths) = profile::isolated_profile(
        "storage_archive::tests::backup_restore_preserves_mail_and_refuses_tampered_or_existing_destination",
    ) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let account = account_for_test("offline-archive@example.test");
    store.insert_account(&account).unwrap();
    let inbox = folder_for_test(account.id, "INBOX", SpecialUse::Inbox);
    store.insert_folder(&inbox).unwrap();
    let message = message_for_test(account.id, inbox.id, "Offline archive fixture");
    store.insert_message_envelope(&message).unwrap();
    let body =
        b"From: fixture@example.test\r\nSubject: Offline archive fixture\r\n\r\nSynthetic body";
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    let reference = blobs.put_message_body(message.id, body).unwrap();
    store.set_message_body_ref(message.id, &reference).unwrap();
    drop(store);

    let health = storage_health_check().await.unwrap();
    assert_eq!(
        health.cache_budget_bytes,
        AppConfig::default().storage.body_cache_max_bytes
    );
    let work = tempfile::tempdir().unwrap();
    let backup = work.path().join("backup");
    let restored = work.path().join("restored");
    assert_eq!(command("--unrelated", &[]), None);
    assert_eq!(command("--storage-backup", &[]), Some(1));
    assert_eq!(command("--storage-backup", &[&backup]), Some(0));
    assert_eq!(command("--storage-backup-verify", &[&backup]), Some(0));
    assert_eq!(
        command("--storage-backup-restore", &[&backup, &restored]),
        Some(0)
    );
    let restored_paths = AppPaths::from_config_dir(&restored);
    let restored_db = MailboxStore::open_app_database_read_only(&restored_paths).unwrap();
    assert_eq!(
        restored_db.message_envelope(message.id).unwrap().subject,
        message.subject
    );
    let restored_blobs = BlobStore::open_app_blobs(&restored_paths).unwrap();
    assert_eq!(restored_blobs.read(&reference).unwrap(), body);
    assert_eq!(
        command("--storage-backup-restore", &[&backup, &restored]),
        Some(1)
    );

    fs::write(backup.join("blobs").join(&reference), b"changed").unwrap();
    assert_eq!(command("--storage-backup-verify", &[&backup]), Some(1));
    let rejected = work.path().join("rejected");
    assert_eq!(
        command("--storage-backup-restore", &[&backup, &rejected]),
        Some(1)
    );
    assert!(!rejected.exists());
    assert_eq!(blobs.read(&reference).unwrap(), body);
    assert_eq!(restored_blobs.read(&reference).unwrap(), body);
}

#[test]
fn encryption_cli_requires_explicit_actions_and_leaves_profile_startable() {
    let Some(paths) = profile::isolated_profile(
        "storage_archive::tests::encryption_cli_requires_explicit_actions_and_leaves_profile_startable",
    ) else {
        return;
    };
    let work = tempfile::tempdir().unwrap();
    let source = work.path().join("absent-source");
    let destination = work.path().join("absent-target");
    assert_eq!(
        command("--storage-encryption-prepare", &[&source, &destination]),
        Some(1)
    );
    assert_eq!(
        command(
            "--storage-encryption-prepare",
            &[&source, &destination, Path::new("invalid")]
        ),
        Some(1)
    );
    assert_eq!(command("--storage-encryption-restore", &[&source]), Some(1));
    assert_eq!(command("--storage-encryption-switch", &[]), Some(1));
    assert_eq!(
        command("--storage-encryption-switch", &[Path::new("activate")]),
        Some(1)
    );
    assert_eq!(
        command("--storage-encryption-switch", &[Path::new("unexpected")]),
        Some(1)
    );
    let expected = i32::from(!cfg!(feature = "sqlcipher"));
    assert_eq!(
        command("--storage-encryption-switch", &[Path::new("status")]),
        Some(expected)
    );
    assert!(!mailbox_storage::storage_encryption_switch_pending(&paths.config_dir()).unwrap());
    ensure_startup_storage_ready().unwrap();
    assert!(!source.exists());
    assert!(!destination.exists());
}

#[cfg(feature = "sqlcipher")]
#[test]
fn encryption_cli_prepares_verifiable_sqlcipher_backup_from_stdin() {
    const KEY: &str = "synthetic-migration-passphrase";
    let keys = serde_json::json!({"destination_passphrase": KEY}).to_string();
    let Some(active) = profile::isolated_profile_with_options(
        "storage_archive::tests::encryption_cli_prepares_verifiable_sqlcipher_backup_from_stdin",
        &[],
        Some(keys.as_bytes()),
    ) else {
        return;
    };
    fs::create_dir_all(active.config_dir()).unwrap();
    let work = tempfile::tempdir().unwrap();
    let source = AppPaths::from_config_dir(work.path().join("source"));
    AppConfig::default().save_to_paths(&source).unwrap();
    let owner = account_for_test("encryption-archive@example.test");
    let db = MailboxStore::open_app_database(&source).unwrap();
    db.insert_account(&owner).unwrap();
    drop(db);
    let destination = work.path().join("encrypted");
    assert_eq!(
        command(
            "--storage-encryption-prepare",
            &[&source.config_dir(), &destination, Path::new("encrypted")]
        ),
        Some(0)
    );
    let encrypted = AppPaths::from_config_dir(&destination);
    assert!(MailboxStore::looks_like_plaintext_sqlite(
        source.database_file()
    ));
    assert!(!MailboxStore::looks_like_plaintext_sqlite(
        encrypted.database_file()
    ));
    assert!(
        MailboxStore::verify_encrypted_database(encrypted.database_file(), "wrong-fixture-key")
            .is_err()
    );
    let reopened = MailboxStore::open_encrypted(encrypted.database_file(), KEY).unwrap();
    assert_eq!(reopened.list_accounts().unwrap()[0].id, owner.id);
    assert!(
        encrypted
            .config_dir()
            .join("mailbox-backup.complete")
            .is_file()
    );
    assert!(
        !fs::read_to_string(encrypted.settings_file())
            .unwrap()
            .contains(KEY)
    );
}
