fn microsoft_recovery_fixture() -> (
    tempfile::TempDir,
    AppPaths,
    MailboxStore,
    Uuid,
    CrashSecrets,
) {
    let (temp, paths, store, mut config, secrets) = setup();
    secrets.crash.set(false);
    let account = config.account_id;
    config.incoming.host = "outlook.office365.com".into();
    store.upsert_account_server_config(&config).unwrap();
    for (kind, value) in [
        (CredentialKind::OAuthRefresh, "original-refresh"),
        (CredentialKind::OAuthAccess, "original-access"),
    ] {
        secrets
            .set_secret(&CredentialTarget::new(account, kind), value)
            .unwrap();
    }
    (temp, paths, store, account, secrets)
}

fn age_oauth_intent(paths: &AppPaths, account: Uuid) {
    std::fs::File::options()
        .write(true)
        .open(journal_io::path(paths, account))
        .unwrap()
        .set_modified(std::time::SystemTime::now() - Duration::from_mins(10))
        .unwrap();
}

#[test]
fn onboarding_microsoft_recovers_a_staged_rotation_even_without_access_stage() {
    let (_temp, paths, store, account, secrets) = microsoft_recovery_fixture();
    let (interrupted, _) =
        journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account).unwrap();
    let intent = journal_io::require_intent(&paths, account, interrupted).unwrap();
    let mut saved = journal_secrets::read(&secrets, &intent, CredentialKind::OAuthRefresh).unwrap();
    saved.next = Some("received-refresh".into());
    journal_secrets::write(&secrets, &intent, CredentialKind::OAuthRefresh, &saved).unwrap();
    secrets
        .delete_secret(&CredentialTarget::new(interrupted, CredentialKind::OAuthAccess))
        .unwrap();
    age_oauth_intent(&paths, account);

    journal::recover_interrupted_microsoft_refresh(&store, &paths, &secrets, account).unwrap();
    let (replacement, refresh) =
        journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account).unwrap();
    assert_ne!(interrupted, replacement);
    assert_eq!(refresh, "received-refresh");
    assert_eq!(
        secrets.get_secret(&CredentialTarget::new(account, CredentialKind::OAuthAccess)).unwrap().as_deref(),
        Some("original-access")
    );
    assert!(journal::finish_oauth_with_store(&store, &paths, &secrets, account, interrupted, &oauth_tokens()).is_err());
}

#[test]
fn onboarding_microsoft_retries_an_interrupted_legacy_refresh_with_no_rotation_stage() {
    let (_temp, paths, store, account, secrets) = microsoft_recovery_fixture();
    let (interrupted, _) =
        journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account).unwrap();
    secrets
        .delete_secret(&CredentialTarget::new(interrupted, CredentialKind::OAuthRefresh))
        .unwrap();
    age_oauth_intent(&paths, account);

    journal::recover_interrupted_microsoft_refresh(&store, &paths, &secrets, account).unwrap();
    let (replacement, refresh) =
        journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account).unwrap();
    assert_ne!(interrupted, replacement);
    assert_eq!(refresh, "original-refresh");
}

#[test]
fn onboarding_microsoft_recovery_skips_live_attempts_and_checks_staged_credential_identity() {
    let (_temp, paths, store, account, secrets) = microsoft_recovery_fixture();
    let (interrupted, _) =
        journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account).unwrap();
    journal::recover_interrupted_microsoft_refresh(&store, &paths, &secrets, account).unwrap();
    assert!(journal_io::require_intent(&paths, account, interrupted).is_ok());

    secrets
        .set_secret(&CredentialTarget::new(account, CredentialKind::OAuthRefresh), "later-refresh")
        .unwrap();
    age_oauth_intent(&paths, account);
    let conflict =
        journal::recover_interrupted_microsoft_refresh(&store, &paths, &secrets, account).unwrap_err();
    assert!(conflict.starts_with("ACCOUNT_ONBOARDING_CONFLICT"));
    assert!(journal_io::require_intent(&paths, account, interrupted).is_ok());
}

#[test]
fn onboarding_microsoft_recovery_does_not_restart_an_authorization_code_exchange() {
    let (_temp, paths, store, account, secrets) = microsoft_recovery_fixture();
    let exchange = journal::begin_oauth_with_store(&store, &paths, &secrets, account).unwrap();
    age_oauth_intent(&paths, account);
    journal::recover_interrupted_microsoft_refresh(&store, &paths, &secrets, account).unwrap();
    assert!(journal_io::require_intent(&paths, account, exchange).is_ok());
}

#[test]
fn onboarding_oauth_closes_unstarted_attempts_without_blocking_retry() {
    let (_temp, paths, store, account, secrets) = microsoft_recovery_fixture();
    let errors = [
        mailbox_core::AppError::Internal {
            code: "OAUTH_WORKER_START_FAILED".into(),
            message: "worker could not start".into(),
            retryable: true,
        },
        mailbox_core::AppError::Network {
            code: "OAUTH_CONNECT_FAILED".into(),
            message: "connection failed before request".into(),
            retryable: true,
        },
    ];
    for error in errors {
        let (id, original) =
            journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account).unwrap();
        assert_eq!(original, "original-refresh");
        assert!(journal::settle_oauth_failure_with_store(&paths, &secrets, account, id, &error).unwrap());
        assert!(journal_io::load(&paths, account).unwrap().is_none());
    }
}
