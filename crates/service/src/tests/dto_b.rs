use super::*;

#[test]
fn unlocked_app_lock_accepts_timeout_change_without_replacing_passphrase() {
    let target = app_lock_passphrase_target();
    let store = RecordingSecretStore::with_target(&target, "lock-secret");
    let mut config = AppConfig::default();
    config.app_lock.enabled = true;
    config.app_lock.max_failed_attempts = 3;
    let mut state = AppLockRuntimeState {
        last_activity_epoch_secs: Some(100),
        ..AppLockRuntimeState::default()
    };
    let status = update_app_lock_config(
        &mut config,
        &store,
        &mut state,
        AppLockSetRequestDto {
            enabled: true,
            passphrase: None,
            auto_lock_timeout_secs: Some(60),
            max_failed_attempts: None,
        },
        110,
    )
    .expect("已解锁且有现存口令时可以单独保存超时");
    assert!(!status.locked);
    assert_eq!(status.auto_lock_timeout_secs, Some(60));
    assert_eq!(status.max_failed_attempts, 3);
    assert_eq!(
        store.get_secret(&target).unwrap().as_deref(),
        Some("lock-secret")
    );
}

#[test]
fn app_lock_enable_stores_passphrase_and_successful_unlock_resets_failures() {
    let store = RecordingSecretStore::empty();
    let mut config = AppConfig::default();
    let mut state = AppLockRuntimeState::default();

    let status = update_app_lock_config(
        &mut config,
        &store,
        &mut state,
        AppLockSetRequestDto {
            enabled: true,
            passphrase: Some("lock-secret".to_owned()),
            auto_lock_timeout_secs: Some(60),
            max_failed_attempts: Some(3),
        },
        100,
    )
    .expect("app lock enables");

    assert!(status.enabled);
    assert!(status.locked);
    assert!(status.passphrase_configured);
    assert_eq!(config.app_lock.auto_lock_timeout_secs, Some(60));
    assert_eq!(
        store
            .get_secret(&app_lock_passphrase_target())
            .expect("app lock secret reads")
            .as_deref(),
        Some("lock-secret")
    );

    let unlocked = verify_app_lock_passphrase(&config, &store, &mut state, "lock-secret", 110)
        .expect("app lock unlocks");
    assert!(!unlocked.locked);
    assert_eq!(unlocked.failed_attempts, 0);
    assert_eq!(state.last_activity_epoch_secs, Some(110));
}

#[test]
fn app_lock_rejects_wrong_passphrase_and_auto_locks_after_idle_timeout() {
    let target = app_lock_passphrase_target();
    let store = RecordingSecretStore::with_target(&target, "lock-secret");
    let mut config = AppConfig::default();
    config.app_lock.enabled = true;
    config.app_lock.auto_lock_timeout_secs = Some(10);
    config.app_lock.max_failed_attempts = 2;
    let mut state = AppLockRuntimeState {
        locked: false,
        failed_attempts: 0,
        last_activity_epoch_secs: Some(100),
        ..AppLockRuntimeState::default()
    };

    let failed = verify_app_lock_passphrase(&config, &store, &mut state, "bad", 101)
        .expect("failed unlock reports status");
    assert!(failed.locked);
    assert_eq!(failed.failed_attempts, 1);

    let locked_out = verify_app_lock_passphrase(&config, &store, &mut state, "bad", 102)
        .expect_err("second failed unlock reaches max attempts");
    assert!(locked_out.contains("APP_LOCK_MAX_ATTEMPTS"));

    let status = app_lock_status_from_config(&config, &store, &mut state, 111)
        .expect("app lock status reads");
    assert!(status.locked);
    assert_eq!(status.failed_attempts, 2);
}

#[test]
fn app_lock_status_starts_locked_after_process_restart_when_enabled() {
    let target = app_lock_passphrase_target();
    let store = RecordingSecretStore::with_target(&target, "lock-secret");
    let mut config = AppConfig::default();
    config.app_lock.enabled = true;
    let mut state = AppLockRuntimeState::default();

    let status = app_lock_status_from_config(&config, &store, &mut state, 1_700_000_000)
        .expect("app lock status reads");

    assert!(status.enabled);
    assert!(
        status.locked,
        "启用应用锁后进程重启必须保持锁定，直到用户输入口令"
    );
    assert!(state.locked);
}

#[test]
fn app_lock_disable_requires_current_passphrase() {
    let store = RecordingSecretStore::empty();
    let mut config = AppConfig::default();
    let mut state = AppLockRuntimeState::default();
    update_app_lock_config(
        &mut config,
        &store,
        &mut state,
        AppLockSetRequestDto {
            enabled: true,
            passphrase: Some("lock-secret".to_owned()),
            auto_lock_timeout_secs: Some(60),
            max_failed_attempts: Some(3),
        },
        100,
    )
    .expect("app lock enables");

    let wrong = update_app_lock_config(
        &mut config,
        &store,
        &mut state,
        AppLockSetRequestDto {
            enabled: false,
            passphrase: Some("wrong".to_owned()),
            auto_lock_timeout_secs: None,
            max_failed_attempts: None,
        },
        110,
    )
    .expect_err("wrong passphrase must not disable app lock");
    assert!(
        wrong.contains("APP_LOCK") || wrong.to_lowercase().contains("passphrase"),
        "disable error should mention lock/passphrase, got {wrong}"
    );
    assert!(config.app_lock.enabled);
    assert!(
        store
            .get_secret(&app_lock_passphrase_target())
            .expect("secret reads")
            .is_some()
    );

    let disabled = update_app_lock_config(
        &mut config,
        &store,
        &mut state,
        AppLockSetRequestDto {
            enabled: false,
            passphrase: Some("lock-secret".to_owned()),
            auto_lock_timeout_secs: None,
            max_failed_attempts: None,
        },
        120,
    )
    .expect("correct passphrase disables app lock");
    assert!(!disabled.enabled);
    assert!(!config.app_lock.enabled);
}

#[test]
fn crypto_key_request_and_dto_preserve_trust_and_capabilities() {
    let account_id = Uuid::new_v4();
    let request = CryptoKeyUpsertRequestDto {
        key_id: None,
        account_id: account_id.to_string(),
        identity_id: None,
        contact_id: None,
        email: "alice@example.com".to_owned(),
        kind: "pgp_public_key".to_owned(),
        fingerprint: "0123456789ABCDEF".to_owned(),
        display_name: Some("Alice".to_owned()),
        not_before_epoch_secs: None,
        not_after_epoch_secs: None,
        can_sign: Some(false),
        can_encrypt: Some(true),
        has_private_key: Some(false),
        trust_level: Some("trusted".to_owned()),
        public_material_ref: Some("blob://public".to_owned()),
        private_material_ref: None,
        rev: None,
    };

    let record = request.into_record().expect("crypto key record builds");
    let dto = CryptoKeyDto::from_record(record.clone());

    assert_eq!(record.account_id, account_id);
    assert_eq!(record.kind, CryptoKeyKind::PgpPublicKey);
    assert_eq!(record.trust_level, CryptoTrustLevel::Trusted);
    assert!(record.can_encrypt);
    assert_eq!(dto.kind, "pgp_public_key");
    assert_eq!(dto.trust_level, "trusted");
    assert_eq!(dto.public_material_ref.as_deref(), Some("blob://public"));
}

#[test]
fn mail_security_scan_dto_reports_blocked_resources_and_link_risks() {
    let result = mail_security_scan(MailSecurityScanRequestDto {
        html: r#"
                <img src="https://tracker.example/open.gif" width="1" height="1">
                <a href="https://bit.ly/reset">https://bank.example/reset</a>
            "#
        .to_owned(),
    });

    assert_eq!(result.remote_resources.len(), 1);
    assert_eq!(result.remote_resources[0].kind, "image");
    assert!(result.remote_resources[0].blocked);
    assert!(result.remote_resources[0].tracking_pixel);
    assert_eq!(result.tracking_pixel_count, 1);
    assert_eq!(result.suspicious_links.len(), 1);
    assert!(result.has_phishing_risk);
    assert!(
        result.suspicious_links[0]
            .reasons
            .contains(&"known_shortener".to_owned())
    );
}

#[test]
fn app_bridge_manifest_exposes_command_and_event_contracts() {
    let manifest = app_bridge_manifest();

    assert!(manifest.commands.contains(&"message_list_unified_inbox"));
    assert!(manifest.commands.contains(&"mail_security_scan"));
    assert!(manifest.commands.contains(&"llm_config_get"));
    assert!(manifest.commands.contains(&"llm_config_set"));
    assert!(manifest.commands.contains(&"llm_config_test"));
    assert!(manifest.commands.contains(&"ai_summarize_message"));
    assert!(manifest.commands.contains(&"ai_summarize_thread"));
    assert!(manifest.commands.contains(&"ai_draft_reply"));
    assert!(manifest.commands.contains(&"ai_job_status"));
    assert!(manifest.commands.contains(&"ai_cancel"));
    assert!(manifest.commands.contains(&"mail_stats_heatmap"));
    assert!(manifest.commands.contains(&"mail_stats_overview"));
    assert!(manifest.commands.contains(&"mail_stats_day_senders"));
    assert!(manifest.commands.contains(&"unsubscribe_scan"));
    assert!(manifest.commands.contains(&"unsubscribe_scan_start"));
    assert!(manifest.commands.contains(&"unsubscribe_scan_status"));
    assert!(
        manifest
            .commands
            .contains(&"unsubscribe_exclude_keywords_get")
    );
    assert!(
        manifest
            .commands
            .contains(&"unsubscribe_exclude_keywords_set")
    );
    assert!(manifest.events.contains(&"mail://new"));
    assert!(manifest.events.contains(&"sync://progress"));
    assert_eq!(manifest.error_shape.code, "VALIDATION_ERROR");
    assert!(manifest.dto_boundary_note.contains("core"));
}

#[test]
fn llm_status_reports_secret_presence_without_exposing_key() {
    let target = llm_api_key_target();
    let store = RecordingSecretStore::with_target(&target, "sk-test-secret");
    let mut config = AppConfig::default();
    config.llm.enabled = true;
    config.llm.base_url = Some("https://llm.example.com/v1".to_owned());
    config.llm.model = Some("mailbox-test".to_owned());

    let status = llm_config_status_from_config(&config, &store).expect("llm status reads");

    assert!(status.enabled);
    assert!(!status.privacy_notice_acknowledged);
    assert_eq!(
        status.base_url.as_deref(),
        Some("https://llm.example.com/v1")
    );
    assert_eq!(status.model.as_deref(), Some("mailbox-test"));
    assert!(status.has_api_key);
    assert!(status.requires_api_key);
}

#[test]
fn llm_app_level_keyring_target_is_stable() {
    assert_eq!(
        llm_api_key_target().canonical_name(),
        "mailbox/00000000-0000-0000-0000-000000000000/llm_api_key"
    );
}

#[test]
fn llm_config_validation_rejects_invalid_generation_limits() {
    let mut request = LlmConfigSetRequestDto {
        enabled: true,
        base_url: Some("https://llm.example.com/v1".to_owned()),
        model: Some("mailbox-test".to_owned()),
        max_tokens: 0,
        temperature: "0.3".to_owned(),
        timeout_secs: 30,
        summarize_max_input_chars: 6_000,
        api_key: Some("sk-test".to_owned()),
        clear_api_key: None,
        test_connection: Some(false),
        acknowledge_privacy_notice: None,
    };

    assert!(matches!(
        validate_llm_config_request(&request),
        Err(AppError::Validation { code, .. }) if code == "LLM_MAX_TOKENS_INVALID"
    ));

    request.max_tokens = 128;
    request.temperature = "3.0".to_owned();
    assert!(matches!(
        validate_llm_config_request(&request),
        Err(AppError::Validation { code, .. }) if code == "LLM_TEMPERATURE_INVALID"
    ));

    request.temperature = "0.3".to_owned();
    request.timeout_secs = 0;
    assert!(matches!(
        validate_llm_config_request(&request),
        Err(AppError::Validation { code, .. }) if code == "LLM_TIMEOUT_INVALID"
    ));
}

#[test]
fn llm_privacy_notice_is_required_before_persisted_enable() {
    let config = AppConfig::default();
    let request = LlmConfigSetRequestDto {
        enabled: true,
        base_url: None,
        model: Some("llama3.2".to_owned()),
        max_tokens: 128,
        temperature: "0".to_owned(),
        timeout_secs: 30,
        summarize_max_input_chars: 6_000,
        api_key: None,
        clear_api_key: None,
        test_connection: Some(false),
        acknowledge_privacy_notice: None,
    };

    let result = ensure_llm_privacy_notice(&config, &request, true);

    assert!(matches!(
        result,
        Err(AppError::Validation { code, .. }) if code == "AI_PRIVACY_NOTICE_REQUIRED"
    ));
    assert!(!config.llm.enabled);
    assert!(!config.llm.privacy_notice_acknowledged);
}

#[test]
fn message_summary_input_truncates_on_char_boundary() {
    let (input, truncated) =
        summary_input_from_body("  一二三四五  ", 3).expect("summary input builds");

    assert_eq!(input, "一二三");
    assert!(truncated);
}

#[test]
fn message_summary_rejects_empty_body_and_disabled_privacy() {
    assert!(matches!(
        summary_input_from_body(" \n\t ", 10),
        Err(AppError::Validation { code, .. }) if code == "AI_SUMMARY_BODY_EMPTY"
    ));
    assert!(matches!(
        ensure_ai_privacy_enabled(&AppConfig::default()),
        Err(AppError::Validation { code, .. }) if code == "AI_PRIVACY_DISABLED"
    ));
}

#[test]
fn ai_job_status_dto_preserves_cancelled_state() {
    let job_id = Uuid::new_v4();
    let message_id = Uuid::new_v4();
    let record = AiJobRecord {
        job_id,
        status: AiJobStatus::Cancelled,
        feature: "message_summary".to_owned(),
        message_id: Some(message_id),
        thread_id: None,
        result: None,
        error: Some("cancelled".to_owned()),
        truncated: false,
        progress: None,
        deid: None,
    };

    let dto = AiJobStatusDto::from_record(&record);

    assert_eq!(dto.job_id, job_id.to_string());
    assert_eq!(dto.status, "cancelled");
    assert_eq!(dto.message_id, Some(message_id.to_string()));
    assert_eq!(dto.error.as_deref(), Some("cancelled"));
}
