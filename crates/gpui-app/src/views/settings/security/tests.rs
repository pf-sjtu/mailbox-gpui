use super::{encryption::encryption_details, *};
use crate::i18n::{I18n, Locale};

fn configured_lock() -> AppLockStatusDto {
    AppLockStatusDto {
        enabled: true,
        locked: false,
        passphrase_configured: true,
        auto_lock_timeout_secs: None,
        failed_attempts: 0,
        max_failed_attempts: 3,
    }
}

#[test]
fn lock_form_distinguishes_current_secret_from_new_secret() {
    let status = configured_lock();
    assert_ne!(lock_secret_field(false), lock_secret_field(true));
    assert!(lock_request(&status, false, String::new(), None).is_err());
    let disable = lock_request(&status, false, "current passphrase".to_owned(), None).unwrap();
    assert!(!disable.enabled);
    assert_eq!(disable.passphrase.as_deref(), Some("current passphrase"));
    let save = lock_request(&status, true, String::new(), Some(90)).unwrap();
    assert!(save.enabled);
    assert!(save.passphrase.is_none());
    assert_eq!(save.auto_lock_timeout_secs, Some(90));
    assert_eq!(save.max_failed_attempts, Some(3));
}

#[test]
fn encryption_policy_and_database_format_are_independent_in_both_locales() {
    let status = DatabaseEncryptionStatusDto {
        enabled: true,
        sqlcipher_available: true,
        passphrase_configured: true,
        database_format: "plaintext",
        plaintext_blobs: 4,
        encrypted_blobs: 1,
        encrypt_new_blobs: true,
    };
    for (locale, format, policy) in [
        (Locale::ZhCn, "明文 SQLite", "新写入加密已启用"),
        (
            Locale::EnUs,
            "Plaintext SQLite",
            "Encryption for new data is on",
        ),
    ] {
        let [actual, effective, files] = encryption_details(I18n::new(locale), &status);
        assert!(actual.contains(format));
        assert_eq!(effective, policy);
        assert!(files.contains('4') && files.contains('1'));
    }
}

#[cfg(all(feature = "ui-harness", feature = "sqlcipher"))]
#[test]
fn security_form_and_services_use_only_fixture_credentials() {
    const PROFILE: &str = "MAILBOX_SECURITY_TEST_PROFILE";
    if let Some(root) = std::env::var_os(PROFILE) {
        use mailbox_core::{AppConfig, AppPaths, CredentialKind, CredentialTarget, SecretStore};
        use mailbox_service::{
            dtos::{AppLockUnlockRequestDto, DatabaseEncryptionSetRequestDto},
            system::{app_lock_unlock, database_encryption_set},
            ui_harness::{AppSecretStore, BlobStore, MailboxStore},
        };

        let paths = AppPaths::default_paths().unwrap();
        assert_eq!(
            paths.config_dir(),
            std::path::PathBuf::from(root).join(".config/mailbox")
        );
        let lock_target = CredentialTarget::new(uuid::Uuid::nil(), CredentialKind::AppLock);
        assert!(AppSecretStore.get_secret(&lock_target).is_err());
        assert!(
            AppSecretStore
                .set_secret(&lock_target, "synthetic")
                .is_err()
        );
        assert!(AppSecretStore.delete_secret(&lock_target).is_err());
        assert!(
            AppSecretStore
                .with_exclusive(|| panic!("未安装时不得执行回调"))
                .is_err()
        );
        AppSecretStore::install().unwrap();

        let mut config = AppConfig::default();
        config.database_encryption.enabled = false;
        config.save_to_paths(&paths).unwrap();
        drop(MailboxStore::open_app_database(&paths).unwrap());
        let start = AppSecretStore::operation_count();
        drop(BlobStore::open_app_blobs(&paths).unwrap());
        assert!(AppSecretStore::operation_count() > start);
        let status = app_lock_status().unwrap();
        let enable = lock_request(&status, true, "synthetic".to_owned(), Some(60)).unwrap();
        assert!(app_lock_set(enable).unwrap().locked);
        let status = app_lock_unlock(AppLockUnlockRequestDto {
            passphrase: "synthetic".to_owned(),
        })
        .unwrap();
        let save = lock_request(&status, true, String::new(), Some(120)).unwrap();
        let status = app_lock_set(save).unwrap();
        assert_eq!(status.auto_lock_timeout_secs, Some(120));
        assert_eq!(
            AppSecretStore.get_secret(&lock_target).unwrap().as_deref(),
            Some("synthetic")
        );
        let bad = lock_request(&status, false, "incorrect".to_owned(), None).unwrap();
        assert!(
            app_lock_set(bad)
                .unwrap_err()
                .contains("APP_LOCK_PASSPHRASE_MISMATCH")
        );
        let disable = lock_request(&status, false, "synthetic".to_owned(), None).unwrap();
        assert!(!app_lock_set(disable).unwrap().enabled);
        assert!(AppSecretStore.get_secret(&lock_target).unwrap().is_none());
        let db = mailbox_service::platform::block_on(database_encryption_set(
            DatabaseEncryptionSetRequestDto {
                enabled: true,
                passphrase: Some("synthetic-db".to_owned()),
            },
        ))
        .unwrap();
        assert_eq!(db.database_format, "plaintext");
        assert!(db.encrypt_new_blobs);
        return;
    }

    let root = std::env::temp_dir().join(format!("mailbox-security-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    let test = format!(
        "{}::security_form_and_services_use_only_fixture_credentials",
        module_path!().split_once("::").unwrap().1
    );
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &test])
        .env(PROFILE, &root)
        .env("USERPROFILE", &root)
        .env("HOME", &root)
        .env("TEMP", &root)
        .env("TMP", &root)
        .output();
    std::fs::remove_dir_all(&root).unwrap();
    let output = result.unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
