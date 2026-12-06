use super::{isolated_profile, request};
use mailbox_core::{
    AppConfig, CredentialKind, CredentialTarget, NotificationSettings, SecretStore, SyncPreferences,
};
use mailbox_service::{
    ai,
    config_commands::{
        self, NotificationSettingsSetRequestDto, StorageCacheConfigDto,
        SyncPreferencesSetRequestDto,
    },
    system,
};
use mailbox_storage::AppSecretStore;
use serde_json::json;
use std::fs;
use uuid::Uuid;

#[test]
fn theme_and_layout_preferences_roundtrip_without_replacing_workspace_settings() {
    let Some(paths) = isolated_profile(
        "config::theme_and_layout_preferences_roundtrip_without_replacing_workspace_settings",
    ) else {
        return;
    };
    assert!(system::theme_preference_get().unwrap().is_none());
    assert!(system::layout_preference_get().unwrap().is_none());
    let previous_save = system::settings_last_saved_get().unwrap();
    let config = AppConfig {
        sync: Some(SyncPreferences {
            auto_sync_enabled: false,
            ..SyncPreferences::default()
        }),
        ..AppConfig::default()
    };
    config.save_to_paths(&paths).unwrap();
    let imported = system::theme_preference_set(request(json!({
        "palette": "removed-legacy-palette", "mode": "unsupported-legacy-mode"
    })))
    .unwrap();
    assert_eq!(
        (imported.palette.as_str(), imported.mode.as_str()),
        ("sand_graphite", "system")
    );
    let theme =
        system::theme_preference_set(request(json!({"palette": "anthropic", "mode": "dark"})))
            .unwrap();
    assert_eq!(system::theme_preference_get().unwrap(), Some(theme));
    let layout = system::layout_preference_set(request(json!({
        "sidebar_collapsed": true, "mobile_navigation": "drawer"
    })))
    .unwrap();
    assert!(layout.sidebar_collapsed);
    assert_eq!(layout.mobile_navigation, "drawer");
    assert!(
        system::layout_preference_get()
            .unwrap()
            .unwrap()
            .sidebar_collapsed
    );
    let saved = system::settings_touch().unwrap();
    assert_eq!(system::settings_last_saved_get().unwrap(), Some(saved));
    assert!(previous_save.is_none_or(|previous| saved >= previous));
    assert!(!system::get_app_config().unwrap().temp_mail_configured);
    assert!(
        !AppConfig::load_default()
            .unwrap()
            .sync
            .unwrap()
            .auto_sync_enabled
    );
}

#[cfg(feature = "sqlcipher")]
#[tokio::test]
async fn encrypted_database_format_is_observed_and_rekey_requires_migration() {
    use mailbox_storage::{BlobStore, MailboxStore};

    let Some(paths) = isolated_profile(
        "config::encrypted_database_format_is_observed_and_rekey_requires_migration",
    ) else {
        return;
    };
    let empty = system::database_encryption_status().await.unwrap();
    assert_eq!(empty.database_format, "absent");
    assert!(!empty.encrypt_new_blobs);
    let passphrase = Uuid::new_v4().to_string();
    let change = |enabled, secret: Option<&str>| {
        system::database_encryption_set(request(json!({"enabled": enabled, "passphrase": secret})))
    };
    let configured = change(true, Some(&passphrase)).await.unwrap();
    assert_eq!(configured.database_format, "absent");
    assert!(configured.passphrase_configured && configured.encrypt_new_blobs);
    let store = MailboxStore::open_app_database(&paths).unwrap();
    assert!(store.is_schema_current().unwrap());
    drop(store);
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    let reference = blobs
        .put_message_body(Uuid::new_v4(), b"encrypted fixture")
        .unwrap();
    assert!(
        fs::read(paths.blob_dir().join(reference))
            .unwrap()
            .starts_with(b"MBX1")
    );
    let current = system::database_encryption_status().await.unwrap();
    assert_eq!(current.database_format, "sqlcipher");
    assert_eq!((current.encrypted_blobs, current.plaintext_blobs), (1, 0));
    let wrong = change(true, Some("wrong fixture passphrase"))
        .await
        .unwrap_err();
    assert!(
        wrong.contains("DATABASE_REKEY_MIGRATION_REQUIRED"),
        "{wrong}"
    );
    let disable = change(false, None).await.unwrap_err();
    assert!(
        disable.contains("DATABASE_DECRYPT_MIGRATION_REQUIRED"),
        "{disable}"
    );
    assert!(
        AppConfig::load_from_paths(&paths)
            .unwrap()
            .database_encryption
            .enabled
    );
    assert!(
        !fs::read_to_string(paths.settings_file())
            .unwrap()
            .contains(&passphrase)
    );
    assert!(MailboxStore::open_encrypted(paths.database_file(), &passphrase).is_ok());
}

#[test]
fn legacy_preferences_migrate_once_without_overwriting_other_sections() {
    let Some(paths) = isolated_profile(
        "config::legacy_preferences_migrate_once_without_overwriting_other_sections",
    ) else {
        return;
    };
    let mut previous = AppConfig::default();
    previous.storage.trash_retention_days = 14;
    previous.save_to_paths(&paths).unwrap();
    assert!(AppConfig::load_default().unwrap().sync.is_none());
    assert_eq!(
        config_commands::sync_preferences_get().unwrap(),
        SyncPreferences::default()
    );

    let imported = config_commands::sync_preferences_set(SyncPreferencesSetRequestDto {
        preference: SyncPreferences {
            version: 77,
            auto_sync_enabled: false,
            poll_interval_minutes: 0,
            default_lookback_days: 0,
            sync_subscribed_only: true,
        },
        migrate_only: true,
    })
    .unwrap();
    assert_eq!(
        (
            imported.version,
            imported.poll_interval_minutes,
            imported.default_lookback_days
        ),
        (1, 1, 1)
    );
    assert!(!imported.auto_sync_enabled && imported.sync_subscribed_only);
    assert_eq!(
        config_commands::sync_preferences_set(SyncPreferencesSetRequestDto {
            preference: SyncPreferences::default(),
            migrate_only: true,
        })
        .unwrap(),
        imported
    );

    let quiet = NotificationSettings {
        system_enabled: true,
        sound_enabled: false,
    };
    config_commands::notification_settings_set(NotificationSettingsSetRequestDto {
        preference: quiet.clone(),
        migrate_only: true,
    })
    .unwrap();
    config_commands::notification_settings_set(NotificationSettingsSetRequestDto {
        preference: NotificationSettings::default(),
        migrate_only: true,
    })
    .unwrap();
    assert_eq!(config_commands::notification_settings_get().unwrap(), quiet);

    config_commands::storage_cache_config_set(StorageCacheConfigDto {
        body_cache_max_bytes: 0,
    })
    .unwrap();
    assert_eq!(
        config_commands::storage_cache_config_get()
            .unwrap()
            .body_cache_max_bytes,
        0
    );
    let persisted = AppConfig::load_from_paths(&paths).unwrap();
    assert_eq!(persisted.sync, Some(imported));
    assert_eq!(persisted.notifications, Some(quiet));
    assert_eq!(persisted.storage.trash_retention_days, 14);
}

#[tokio::test]
async fn lock_blocks_model_probe_and_preserves_credential_when_policy_changes() {
    let Some(paths) = isolated_profile(
        "config::lock_blocks_model_probe_and_preserves_credential_when_policy_changes",
    ) else {
        return;
    };
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let model_url = format!("http://{}/v1", listener.local_addr().unwrap());
    let passphrase = Uuid::new_v4().to_string();
    let lock_target = CredentialTarget::new(Uuid::nil(), CredentialKind::AppLock);
    let set = |enabled, phrase: Option<&str>, timeout, limit| {
        system::app_lock_set(request(json!({
            "enabled": enabled, "passphrase": phrase, "auto_lock_timeout_secs": timeout,
            "max_failed_attempts": limit
        })))
    };
    let locked = set(true, Some(&passphrase), 120, Some(4)).unwrap();
    assert!(locked.locked && locked.passphrase_configured);
    let probe = ai::llm_config_test(request(json!({
        "enabled": true, "base_url": model_url, "model": "fixture", "max_tokens": 32,
        "temperature": "0", "timeout_secs": 1, "summarize_max_input_chars": 400,
        "acknowledge_privacy_notice": true
    })))
    .await
    .unwrap_err();
    assert!(probe.contains("APP_LOCKED"), "{probe}");
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    let wrong =
        system::app_lock_unlock(request(json!({"passphrase": "wrong fixture value"}))).unwrap();
    assert!(wrong.locked);
    assert_eq!(wrong.failed_attempts, 1);
    let unlocked = system::app_lock_unlock(request(json!({"passphrase": passphrase}))).unwrap();
    assert!(!unlocked.locked);
    assert_eq!(unlocked.failed_attempts, 0);
    let updated = set(true, None, 300, None).unwrap();
    assert_eq!(updated.auto_lock_timeout_secs, Some(300));
    assert_eq!(updated.max_failed_attempts, 4);
    assert_eq!(
        AppSecretStore.get_secret(&lock_target).unwrap().as_deref(),
        Some(passphrase.as_str())
    );
    let raw = fs::read_to_string(paths.settings_file()).unwrap();
    assert!(!raw.contains(&passphrase));
    assert!(system::app_lock_record_activity().unwrap().enabled);
    assert!(system::app_lock_lock().unwrap().locked);
    assert!(
        set(false, Some("wrong fixture value"), 0, None)
            .unwrap_err()
            .contains("APP_LOCK_PASSPHRASE_MISMATCH")
    );
    assert!(!set(false, Some(&passphrase), 0, None).unwrap().enabled);
    assert!(AppSecretStore.get_secret(&lock_target).unwrap().is_none());
}
