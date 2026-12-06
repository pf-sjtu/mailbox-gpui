use super::*;

#[test]
fn message_envelope_dto_preserves_unified_inbox_fields() {
    let envelope = mailbox_core::MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: Uuid::new_v4(),
        folder_id: Uuid::new_v4(),
        from: EmailAddress {
            display_name: Some("Alice".to_owned()),
            address: "alice@example.com".to_owned(),
        },
        subject: "Hello".to_owned(),
        snippet: "Snippet".to_owned(),
        seen: false,
        flagged: true,
        pinned: true,
        has_attachment: true,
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

    let dto = MessageEnvelopeDto::from_envelope(envelope.clone());

    assert_eq!(dto.message_id, envelope.id.to_string());
    assert_eq!(dto.account_id, envelope.account_id.to_string());
    assert_eq!(dto.folder_id, envelope.folder_id.to_string());
    assert_eq!(dto.from_address, envelope.from.address);
    assert_eq!(dto.from_display_name, envelope.from.display_name);
    assert_eq!(dto.subject, "Hello");
    assert_eq!(dto.snippet, "Snippet");
    assert!(!dto.seen);
    assert!(dto.flagged);
    assert!(dto.pinned);
    assert!(dto.has_attachment);
}

#[test]
fn new_mail_notification_dto_preserves_click_target() {
    let notification = NewMailNotification {
        account_id: Uuid::new_v4(),
        folder_id: Uuid::new_v4(),
        message_id: Uuid::new_v4(),
        sender: "Alice".to_owned(),
        subject: "Quarterly review".to_owned(),
        action_json: r#"{"action":"open_message"}"#.to_owned(),
    };

    let dto = NewMailNotificationDto::from_notification(notification.clone());

    assert_eq!(dto.account_id, notification.account_id.to_string());
    assert_eq!(dto.folder_id, notification.folder_id.to_string());
    assert_eq!(dto.message_id, notification.message_id.to_string());
    assert_eq!(dto.sender, "Alice");
    assert_eq!(dto.subject, "Quarterly review");
    assert_eq!(dto.action_json, r#"{"action":"open_message"}"#);
}

#[test]
fn notification_decision_dto_exposes_vip_strength_and_dnd_state() {
    let notification = NewMailNotification {
        account_id: Uuid::new_v4(),
        folder_id: Uuid::new_v4(),
        message_id: Uuid::new_v4(),
        sender: "Alice".to_owned(),
        subject: "VIP update".to_owned(),
        action_json: r#"{"action":"open_message"}"#.to_owned(),
    };
    let decision = NewMailNotificationDecision {
        notification,
        priority: NotificationPriority::Vip,
        strong_reminder: true,
        suppressed_by_dnd: false,
    };

    let dto = NewMailNotificationDecisionDto::from_decision(decision);

    assert_eq!(dto.priority, "vip");
    assert!(dto.strong_reminder);
    assert!(!dto.suppressed_by_dnd);
    assert_eq!(dto.notification.sender, "Alice");
}

#[test]
fn account_credential_cleanup_deletes_every_stable_account_target() {
    let account_id = Uuid::parse_str("11111111-2222-3333-4444-555555555555").expect("uuid parses");
    let store = RecordingSecretStore::new(account_id);

    let removed = delete_account_credentials_with_store(&store, account_id)
        .expect("account credentials delete");

    let expected_parts: Vec<_> = account_credential_kinds()
        .iter()
        .map(|kind| kind.as_target_part().to_owned())
        .collect();
    assert_eq!(removed, expected_parts);
    for kind in account_credential_kinds() {
        assert!(
            store
                .get_secret(&CredentialTarget::new(account_id, *kind))
                .expect("credential reads")
                .is_none()
        );
    }
    assert_eq!(
        store.deleted_targets(),
        account_credential_kinds()
            .iter()
            .map(|kind| CredentialTarget::new(account_id, *kind).canonical_name())
            .collect::<Vec<_>>()
    );
}

#[test]
fn account_remove_deletes_credentials_then_sqlite() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store");
    let account = account_for_test("remove@example.com");
    store.insert_account(&account).expect("account inserts");
    let secrets = RecordingSecretStore::new(account.id);

    let removed =
        remove_account_with_store(&store, &paths, &secrets, account.id).expect("account removal");

    assert_eq!(removed.account_id, account.id.to_string());
    assert!(store.list_accounts().expect("accounts list").is_empty());
    assert!(
        !paths
            .config_dir()
            .join("pending_account_deletes")
            .join(format!("{}.json", account.id))
            .exists()
    );
    for kind in account_credential_kinds() {
        assert!(
            secrets
                .get_secret(&CredentialTarget::new(account.id, *kind))
                .expect("credential reads")
                .is_none()
        );
    }
}

struct FailingDeleteSecretStore;

impl SecretStore for FailingDeleteSecretStore {
    fn set_secret(&self, _target: &CredentialTarget, _secret: &str) -> mailbox_core::AppResult<()> {
        Ok(())
    }

    fn get_secret(&self, _target: &CredentialTarget) -> mailbox_core::AppResult<Option<String>> {
        Ok(Some("stored".to_owned()))
    }

    fn delete_secret(&self, _target: &CredentialTarget) -> mailbox_core::AppResult<bool> {
        Err(mailbox_core::AppError::Auth {
            code: "KEYRING_DELETE_FAILED".to_owned(),
            message: "simulated keyring delete failure".to_owned(),
            retryable: false,
        })
    }
}

#[test]
fn account_remove_keeps_sqlite_row_when_credential_cleanup_fails() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store");
    let account = account_for_test("keep@example.com");
    store.insert_account(&account).expect("account inserts");

    let error = remove_account_with_store(&store, &paths, &FailingDeleteSecretStore, account.id)
        .expect_err("credential failure must abort");

    assert!(
        error.contains("KEYRING_DELETE_FAILED") || error.contains("keyring"),
        "{error}"
    );
    assert_eq!(store.list_accounts().expect("accounts list").len(), 1);
}

#[test]
fn account_remove_replay_completes_leftover_blob_cleanup() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store");
    let account_id = Uuid::new_v4();
    let blobs = BlobStore::open_app_blobs(&paths).expect("blobs");
    let blob_ref = blobs
        .put_message_body(account_id, b"orphan-body")
        .expect("blob");
    let dir = paths.config_dir().join("pending_account_deletes");
    std::fs::create_dir_all(&dir).expect("journal dir");
    std::fs::write(
        dir.join(format!("{account_id}.json")),
        serde_json::json!({
            "account_id": account_id.to_string(),
            "blob_refs": [blob_ref.clone()],
        })
        .to_string(),
    )
    .expect("journal");

    std::fs::write(dir.join(format!("{}.json", Uuid::new_v4())), b"partial").unwrap();
    let completed =
        replay_pending_account_deletes_with_store(&store, &paths, &RecordingSecretStore::empty())
            .expect("replay");

    assert_eq!(completed, 1);
    assert!(blobs.read(&blob_ref).is_err());
    assert!(!dir.join(format!("{account_id}.json")).exists());
}

#[test]
fn database_encryption_enable_requires_sqlcipher() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = RecordingSecretStore::empty();
    let mut config = AppConfig::default();

    let result = update_database_encryption_config_with_paths(
        &mut config,
        &store,
        DatabaseEncryptionSetRequestDto {
            enabled: true,
            passphrase: Some("secret".to_owned()),
        },
        &paths,
    );
    if !MailboxStore::sqlcipher_available() {
        assert!(
            result
                .expect_err("SQLCipher support required")
                .contains("SQLCIPHER_UNAVAILABLE")
        );
        assert!(!config.database_encryption.enabled);
        assert!(
            store
                .get_secret(&database_passphrase_target())
                .unwrap()
                .is_none()
        );
        return;
    }
    result.expect("SQLCipher available");
    assert!(config.database_encryption.enabled);
    assert_eq!(
        store
            .get_secret(&database_passphrase_target())
            .expect("passphrase target reads")
            .as_deref(),
        Some("secret")
    );
}

#[test]
fn database_encryption_enable_succeeds_with_existing_plaintext_database() {
    if !MailboxStore::sqlcipher_available() {
        return;
    }
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    MailboxStore::open(paths.database_file()).expect("plaintext database");
    let store = RecordingSecretStore::empty();
    let mut config = AppConfig::default();

    update_database_encryption_config_with_paths(
        &mut config,
        &store,
        DatabaseEncryptionSetRequestDto {
            enabled: true,
            passphrase: Some("secret".to_owned()),
        },
        &paths,
    )
    .expect("existing plaintext database remains compatible");

    assert!(MailboxStore::looks_like_plaintext_sqlite(
        paths.database_file()
    ));
}

#[test]
fn database_encryption_disable_preserves_app_level_passphrase() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let passphrase_target = database_passphrase_target();
    let store = RecordingSecretStore::with_target(&passphrase_target, "old-secret");
    let mut config = AppConfig::default();
    config.database_encryption.enabled = true;

    update_database_encryption_config_with_paths(
        &mut config,
        &store,
        DatabaseEncryptionSetRequestDto {
            enabled: false,
            passphrase: None,
        },
        &paths,
    )
    .expect("encryption disable updates config");

    assert!(!config.database_encryption.enabled);
    assert!(
        store
            .get_secret(&database_passphrase_target())
            .expect("passphrase target reads")
            .is_some()
    );
}

#[test]
fn database_encryption_disable_allows_existing_plaintext_database() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    MailboxStore::open(paths.database_file()).expect("database");
    let passphrase_target = database_passphrase_target();
    let store = RecordingSecretStore::with_target(&passphrase_target, "old-secret");
    let mut config = AppConfig::default();
    config.database_encryption.enabled = true;

    update_database_encryption_config_with_paths(
        &mut config,
        &store,
        DatabaseEncryptionSetRequestDto {
            enabled: false,
            passphrase: None,
        },
        &paths,
    )
    .expect("plaintext database can disable encryption");

    assert!(!config.database_encryption.enabled);
    assert!(
        store
            .get_secret(&passphrase_target)
            .expect("passphrase target reads")
            .is_some()
    );
}

#[test]
fn database_encryption_disable_rejects_non_plaintext_database_with_sqlcipher() {
    if !MailboxStore::sqlcipher_available() {
        return;
    }
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    std::fs::write(paths.database_file(), b"not-a-sqlite-header").expect("opaque database file");
    let passphrase_target = database_passphrase_target();
    let store = RecordingSecretStore::with_target(&passphrase_target, "old-secret");
    let mut config = AppConfig::default();
    config.database_encryption.enabled = true;

    let error = update_database_encryption_config_with_paths(
        &mut config,
        &store,
        DatabaseEncryptionSetRequestDto {
            enabled: false,
            passphrase: None,
        },
        &paths,
    )
    .expect_err("opaque database requires decrypt migration");

    assert!(error.contains("DATABASE_DECRYPT_MIGRATION_REQUIRED"));
    assert!(config.database_encryption.enabled);
    assert!(
        store
            .get_secret(&passphrase_target)
            .expect("passphrase target reads")
            .is_some()
    );
}
