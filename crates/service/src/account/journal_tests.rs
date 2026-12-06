include!("journal_test_support.rs");
include!("journal_oauth_failure_tests.rs");
include!("journal_oauth_retry_tests.rs");

#[test]
fn onboarding_crash_after_live_write_has_durable_nonsecret_intent() {
    let (_temp, paths, store, config, secrets) = setup();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        super::prepare::activate_with_credentials(
            &store,
            &paths,
            &secrets,
            &config,
            false,
            &[(CredentialKind::ImapPassword, "next-private")],
        )
    }));
    assert!(outcome.is_err());
    let journal = paths
        .config_dir()
        .join("account_onboarding")
        .join(format!("{}.json", config.account_id));
    assert!(
        journal.is_file(),
        "process exit must leave a resumable intent"
    );
    let bytes = std::fs::read_to_string(journal).expect("journal");
    assert!(!bytes.contains("previous-private") && !bytes.contains("next-private"));
}

fn interrupted(
    store: &MailboxStore,
    paths: &AppPaths,
    config: &AccountServerConfig,
    secrets: &CrashSecrets,
) -> journal::Intent {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        super::prepare::activate_with_credentials(
            store,
            paths,
            secrets,
            config,
            false,
            &[
                (CredentialKind::ImapPassword, "next-private"),
                (CredentialKind::SmtpPassword, "smtp-private"),
            ],
        )
    }));
    assert!(result.is_err());
    journal_io::load(paths, config.account_id)
        .expect("read journal")
        .expect("pending")
}

#[test]
fn onboarding_restart_resumes_half_written_credentials_without_new_intent() {
    let (_temp, paths, store, config, secrets) = setup();
    let mut intent = interrupted(&store, &paths, &config, &secrets);
    let id = intent.id;
    drop(store);
    let reopened = MailboxStore::open_app_database(&paths).expect("reopen profile");
    journal::resume(&reopened, &paths, &secrets, &mut intent).expect("resume");
    assert_eq!(
        reopened.account_status(config.account_id).expect("status"),
        AccountStatus::Active
    );
    assert_eq!(
        secrets
            .get_secret(&CredentialTarget::new(
                config.account_id,
                CredentialKind::SmtpPassword
            ))
            .expect("smtp"),
        Some("smtp-private".into())
    );
    assert!(
        journal_io::load(&paths, config.account_id)
            .expect("journal")
            .is_none()
    );
    assert!(
        !secrets
            .values
            .borrow()
            .keys()
            .any(|key| key.contains(&id.to_string()))
    );
    assert_minimal_receipt(&paths, config.account_id);
    secrets.crash.set(true);
    journal::handle(&reopened, &paths, &secrets, config.account_id, id, false)
        .expect("completed resume must not rewrite live secrets");
    journal::handle(&reopened, &paths, &secrets, config.account_id, id, true)
        .expect("completed abort must not rewrite live secrets");
    assert!(
        journal_io::load(&paths, config.account_id)
            .expect("pending")
            .is_none()
    );
}

#[test]
fn onboarding_legacy_receipt_is_compacted_and_never_executed_as_pending() {
    let (_temp, paths, store, mut config, secrets) = setup();
    config.incoming_username = Some("legacy-login-private".into());
    let mut intent = interrupted(&store, &paths, &config, &secrets);
    journal::resume(&store, &paths, &secrets, &mut intent).expect("complete");
    let receipt_path = journal_io::directory(&paths)
        .join("last_completed")
        .join(format!("{}.json", config.account_id));
    std::fs::write(
        &receipt_path,
        serde_json::to_vec(&intent).expect("legacy JSON"),
    )
    .expect("legacy receipt");
    secrets.crash.set(true);
    journal::handle(
        &store,
        &paths,
        &secrets,
        config.account_id,
        intent.id,
        false,
    )
    .expect("completed legacy result");
    assert_minimal_receipt(&paths, config.account_id);
    assert!(journal_io::require_intent(&paths, config.account_id, intent.id).is_err());
    assert!(
        journal_io::load(&paths, config.account_id)
            .expect("no pending")
            .is_none()
    );
    // 即便旧文件被错误标记为非终态，也不得进入可执行的 pending 路径。
    intent.phase = "applying".into();
    std::fs::write(
        receipt_path,
        serde_json::to_vec(&intent).expect("legacy JSON"),
    )
    .expect("invalid legacy");
    assert!(journal::handle(&store, &paths, &secrets, config.account_id, intent.id, true).is_err());
    assert!(
        journal_io::load(&paths, config.account_id)
            .expect("no pending")
            .is_none()
    );
}

#[test]
fn onboarding_abort_restores_previous_and_keeps_existing_account() {
    let (_temp, paths, store, config, secrets) = setup();
    let mut intent = interrupted(&store, &paths, &config, &secrets);
    assert!(remove_account_with_store(&store, &paths, &secrets, config.account_id).is_err());
    journal::abort(&store, &paths, &secrets, &mut intent).expect("abort");
    assert_eq!(
        secrets
            .get_secret(&CredentialTarget::new(
                config.account_id,
                CredentialKind::ImapPassword
            ))
            .expect("imap"),
        Some("previous-private".into())
    );
    assert_eq!(store.account_count().expect("count"), 1);
    assert_eq!(
        store.account_status(config.account_id).expect("status"),
        AccountStatus::NeedsAuth
    );
}

#[test]
fn onboarding_later_credentials_and_stale_intent_are_never_overwritten() {
    let (_temp, paths, store, config, secrets) = setup();
    let mut intent = interrupted(&store, &paths, &config, &secrets);
    secrets
        .set_secret(
            &CredentialTarget::new(config.account_id, CredentialKind::ImapPassword),
            "later-success",
        )
        .expect("later credential");
    assert!(
        journal::resume(&store, &paths, &secrets, &mut intent)
            .expect_err("conflict")
            .contains("CONFLICT")
    );
    assert!(
        journal::abort(&store, &paths, &secrets, &mut intent)
            .expect_err("conflict")
            .contains("CONFLICT")
    );
    assert!(journal_io::require_intent(&paths, config.account_id, Uuid::new_v4()).is_err());
    assert_eq!(
        secrets
            .get_secret(&CredentialTarget::new(
                config.account_id,
                CredentialKind::ImapPassword
            ))
            .expect("current"),
        Some("later-success".into())
    );
    assert!(journal_io::require_clear(&paths, config.account_id).is_err());
}

#[test]
fn onboarding_commit_before_journal_stage_is_not_rolled_back() {
    let (_temp, paths, store, config, secrets) = setup();
    secrets.crash.set(false);
    CRASH_COMMIT.with(|crash| crash.set(true));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        super::prepare::activate_with_credentials(
            &store,
            &paths,
            &secrets,
            &config,
            false,
            &[(CredentialKind::ImapPassword, "next-private")],
        )
    }));
    assert!(result.is_err());
    drop(store);
    let reopened = MailboxStore::open_app_database(&paths).expect("reopen committed DB");
    let mut intent = journal_io::load(&paths, config.account_id)
        .expect("journal")
        .expect("pending");
    assert_eq!(intent.phase, "applying");
    journal::abort(&reopened, &paths, &secrets, &mut intent).expect("detect committed");
    assert_eq!(intent.phase, "committed");
    assert_eq!(
        secrets
            .get_secret(&CredentialTarget::new(
                config.account_id,
                CredentialKind::ImapPassword
            ))
            .expect("current"),
        Some("next-private".into())
    );
}

#[test]
fn onboarding_oauth_unknown_window_never_repeats_network_or_assumes_rollback() {
    let (_temp, paths, store, config, secrets) = setup();
    secrets.crash.set(false);
    let id = journal::begin_oauth_with_store(&store, &paths, &secrets, config.account_id)
        .expect("begin OAuth");
    drop(store);
    let reopened = MailboxStore::open_app_database(&paths).expect("reopen");
    let mut intent =
        journal_io::require_intent(&paths, config.account_id, id).expect("network intent");
    let snapshot = std::fs::read(journal_io::path(&paths, config.account_id)).unwrap();
    let transport_error = mailbox_core::AppError::Network {
        code: "OAUTH_TOKEN_HTTP_FAILED".into(),
        message: "invalid_grant printed without a validated reply".into(),
        retryable: true,
    };
    assert!(
        !journal::settle_oauth_failure_with_store(
            &paths,
            &secrets,
            config.account_id,
            id,
            &transport_error
        )
        .unwrap()
    );
    assert_eq!(
        std::fs::read(journal_io::path(&paths, config.account_id)).unwrap(),
        snapshot
    );
    assert!(
        journal::resume(&reopened, &paths, &secrets, &mut intent)
            .expect_err("unknown result")
            .contains("REAUTH_REQUIRED")
    );
    journal::abort(&reopened, &paths, &secrets, &mut intent).expect("abandon unknown window");
    assert_eq!(intent.phase, "aborted_recoverable");
    assert_eq!(reopened.account_count().expect("count"), 1);
}

fn oauth_tokens() -> mailbox_core::OAuthTokenSet {
    mailbox_core::OAuthTokenSet {
        access_token: "new-access-private".into(),
        refresh_token: Some("rotated-refresh-private".into()),
        expires_in: Some(3600),
        token_type: None,
        scope: None,
    }
}

#[test]
fn onboarding_oauth_abort_after_half_live_write_preserves_rotated_refresh() {
    let (_temp, paths, store, config, secrets) = setup();
    let id = journal::begin_oauth_with_store(&store, &paths, &secrets, config.account_id)
        .expect("begin");
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        journal::finish_oauth_with_store(
            &store,
            &paths,
            &secrets,
            config.account_id,
            id,
            &oauth_tokens(),
        )
    }));
    assert!(outcome.is_err());
    drop(store);
    let reopened = MailboxStore::open_app_database(&paths).expect("reopen");
    let mut intent = journal_io::require_intent(&paths, config.account_id, id).expect("pending");
    journal::abort(&reopened, &paths, &secrets, &mut intent)
        .expect("preserve returned credentials");
    assert_eq!(
        secrets
            .get_secret(&CredentialTarget::new(
                config.account_id,
                CredentialKind::OAuthRefresh
            ))
            .expect("refresh"),
        Some("rotated-refresh-private".into())
    );
    assert_eq!(
        secrets
            .get_secret(&CredentialTarget::new(
                config.account_id,
                CredentialKind::OAuthAccess
            ))
            .expect("access"),
        Some("new-access-private".into())
    );
    assert_eq!(intent.phase, "aborted_recoverable");
}

#[test]
fn onboarding_oauth_keyring_staging_failure_is_not_a_network_attempt() {
    let (_temp, paths, store, config, secrets) = setup();
    secrets.crash.set(false);
    secrets.crash_stage_access.set(true);

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        journal::begin_oauth_with_store(&store, &paths, &secrets, config.account_id)
    }));
    assert!(result.is_err(), "预期在暂存 access 凭据时中断");

    let mut intent = journal_io::load(&paths, config.account_id)
        .expect("读取接入记录")
        .expect("保留中断记录");
    assert_eq!(intent.phase, "staging", "本地暂存尚未完成，也没有发起请求");
    assert!(
        journal::resume(&store, &paths, &secrets, &mut intent)
            .expect_err("未发出请求无法恢复")
            .starts_with("ACCOUNT_ONBOARDING_OAUTH_NOT_STARTED")
    );
    journal::abort(&store, &paths, &secrets, &mut intent).expect("清理暂存");
    assert_eq!(intent.phase, "aborted");
    assert!(
        journal_io::load(&paths, config.account_id)
            .unwrap()
            .is_none()
    );
    assert!(
        !secrets
            .values
            .borrow()
            .keys()
            .any(|key| key.contains(&intent.id.to_string()))
    );
}

#[test]
fn onboarding_oauth_refresh_requires_nonblank_token_before_recording_attempt() {
    let (_temp, paths, store, config, secrets) = setup();
    secrets.crash.set(false);
    let account = config.account_id;
    let target = CredentialTarget::new(account, CredentialKind::OAuthRefresh);
    for token in [None, Some(" \t ")] {
        if let Some(token) = token {
            secrets.set_secret(&target, token).expect("空白令牌");
        }
        let error = journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account)
            .expect_err("拒绝缺失或空白的令牌");
        assert!(error.starts_with("OAUTH_REFRESH_TOKEN_MISSING"));
        assert!(
            journal_io::load(&paths, account)
                .expect("接入记录")
                .is_none()
        );
    }

    secrets
        .set_secret(&target, "original-refresh-private")
        .expect("有效令牌");
    let (id, refresh) = journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account)
        .expect("记录实际刷新窗口");
    assert_eq!(refresh, "original-refresh-private");
    let record = journal_io::path(&paths, account);
    let before = std::fs::read(&record).expect("现有网络记录");
    assert_eq!(
        journal_io::require_intent(&paths, account, id)
            .unwrap()
            .phase,
        "oauth_network"
    );
    assert!(journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account).is_err());
    assert_eq!(std::fs::read(record).expect("原接入记录"), before);
}

#[test]
fn onboarding_oauth_abort_preserves_refresh_received_before_access_staging_crash() {
    let (_temp, paths, store, config, secrets) = setup();
    secrets.crash.set(false);
    let id = journal::begin_oauth_with_store(&store, &paths, &secrets, config.account_id)
        .expect("begin");
    secrets.crash_stage_access.set(true);
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        journal::finish_oauth_with_store(
            &store,
            &paths,
            &secrets,
            config.account_id,
            id,
            &oauth_tokens(),
        )
    }));
    assert!(outcome.is_err());
    let mut intent = journal_io::require_intent(&paths, config.account_id, id).expect("pending");
    assert_eq!(intent.phase, "oauth_network");
    assert!(
        journal::settle_oauth_failure_with_store(
            &paths,
            &secrets,
            config.account_id,
            id,
            &definite_oauth_rejection()
        )
        .is_err()
    );
    journal::abort(&store, &paths, &secrets, &mut intent).expect("preserve partial response");
    assert_eq!(
        secrets
            .get_secret(&CredentialTarget::new(
                config.account_id,
                CredentialKind::OAuthRefresh
            ))
            .expect("refresh"),
        Some("rotated-refresh-private".into())
    );
    assert_eq!(
        secrets
            .get_secret(&CredentialTarget::new(
                config.account_id,
                CredentialKind::OAuthAccess
            ))
            .expect("access"),
        None
    );
}

#[test]
fn onboarding_committed_then_changed_credentials_cannot_trigger_old_rollback() {
    let (_temp, paths, store, config, secrets) = setup();
    secrets.crash.set(false);
    CRASH_COMMIT.with(|crash| crash.set(true));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        super::prepare::activate_with_credentials(
            &store,
            &paths,
            &secrets,
            &config,
            false,
            &[
                (CredentialKind::ImapPassword, "next-private"),
                (CredentialKind::SmtpPassword, "smtp-private"),
            ],
        )
    }));
    assert!(result.is_err());
    secrets
        .set_secret(
            &CredentialTarget::new(config.account_id, CredentialKind::ImapPassword),
            "previous-private",
        )
        .expect("later change");
    let mut intent = journal_io::load(&paths, config.account_id)
        .expect("journal")
        .expect("pending");
    assert!(
        journal::abort(&store, &paths, &secrets, &mut intent).is_err(),
        "committed metadata must never authorize old rollback"
    );
    assert_eq!(
        secrets
            .get_secret(&CredentialTarget::new(
                config.account_id,
                CredentialKind::SmtpPassword
            ))
            .expect("smtp"),
        Some("smtp-private".into())
    );
}
