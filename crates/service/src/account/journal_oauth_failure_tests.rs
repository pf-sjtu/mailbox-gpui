fn definite_oauth_rejection() -> mailbox_core::AppError {
    mailbox_core::AppError::Auth {
        code: "OAUTH_INVALID_GRANT".into(),
        message: "OAuth grant was rejected".into(),
        retryable: false,
    }
}

#[test]
fn onboarding_refresh_block_accepts_out_of_band_replacement_after_reopen() {
    let (_temp, paths, store, config, secrets) = setup();
    secrets.crash.set(false);
    let account = config.account_id;
    let refresh = CredentialTarget::new(account, CredentialKind::OAuthRefresh);
    secrets
        .set_secret(&refresh, "stale-refresh-private")
        .unwrap();
    let (id, _) =
        journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account).unwrap();
    let mut intent = journal_io::require_intent(&paths, account, id).unwrap();
    journal::abort(&store, &paths, &secrets, &mut intent).unwrap();

    drop(store);
    let store = MailboxStore::open_app_database(&paths).unwrap();
    assert!(
        journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account)
            .unwrap_err()
            .starts_with("ACCOUNT_ONBOARDING_REAUTH_REQUIRED")
    );
    secrets
        .set_secret(&refresh, "external-refresh-private")
        .unwrap();
    let (id, token) =
        journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account).unwrap();
    assert_eq!(token, "external-refresh-private");
    journal::settle_oauth_failure_with_store(
        &paths,
        &secrets,
        account,
        id,
        &definite_oauth_rejection(),
    )
    .unwrap();
    secrets
        .set_secret(&refresh, "stale-refresh-private")
        .unwrap();
    assert!(
        journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account)
            .unwrap_err()
            .starts_with("ACCOUNT_ONBOARDING_REAUTH_REQUIRED")
    );
}

#[test]
fn onboarding_oauth_refresh_keeps_earlier_unknown_tokens_blocked() {
    let (_temp, paths, store, config, secrets) = setup();
    secrets.crash.set(false);
    let account = config.account_id;
    let refresh = CredentialTarget::new(account, CredentialKind::OAuthRefresh);
    let tokens = ["first-refresh-private", "second-refresh-private"];
    for value in tokens {
        secrets.set_secret(&refresh, value).unwrap();
        let (id, sent) =
            journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account).unwrap();
        assert_eq!(sent, value);
        let mut intent = journal_io::require_intent(&paths, account, id).unwrap();
        journal::abort(&store, &paths, &secrets, &mut intent).unwrap();
    }
    for value in tokens {
        secrets.set_secret(&refresh, value).unwrap();
        assert!(
            journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account)
                .unwrap_err()
                .starts_with("ACCOUNT_ONBOARDING_REAUTH_REQUIRED")
        );
    }
}

#[test]
fn onboarding_oauth_block_write_failure_keeps_recoverable_network_intent() {
    let (_temp, paths, store, config, secrets) = setup();
    secrets.crash.set(false);
    let account = config.account_id;
    let refresh = CredentialTarget::new(account, CredentialKind::OAuthRefresh);
    secrets
        .set_secret(&refresh, "stale-refresh-private")
        .unwrap();
    let (id, _) =
        journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account).unwrap();
    // 确认中止保护的是实际发出的令牌，即使脚本已在网络等待期间更新凭据。
    secrets
        .set_secret(&refresh, "external-refresh-private")
        .unwrap();
    secrets.fail_refresh_block_write.set(true);
    let mut intent = journal_io::require_intent(&paths, account, id).unwrap();
    assert_eq!(
        journal::abort(&store, &paths, &secrets, &mut intent).unwrap_err(),
        "ACCOUNT_ONBOARDING_KEYRING_WRITE_FAILED"
    );
    let mut intent = journal_io::require_intent(&paths, account, id).unwrap();
    assert_eq!(intent.phase, "oauth_network");
    assert!(journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account).is_err());
    journal::abort(&store, &paths, &secrets, &mut intent).unwrap();
    secrets
        .set_secret(&refresh, "stale-refresh-private")
        .unwrap();
    assert!(
        journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account)
            .unwrap_err()
            .starts_with("ACCOUNT_ONBOARDING_REAUTH_REQUIRED")
    );
    secrets
        .set_secret(&refresh, "external-refresh-private")
        .unwrap();
    assert!(journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account).is_ok());
}

#[test]
fn onboarding_legacy_refresh_block_requires_authorization_with_usable_replacement() {
    let (_temp, paths, store, config, secrets) = setup();
    secrets.crash.set(false);
    let account = config.account_id;
    let refresh = CredentialTarget::new(account, CredentialKind::OAuthRefresh);
    journal_io::block_legacy_oauth_refresh(&paths, account).unwrap();
    secrets
        .set_secret(&refresh, "external-refresh-private")
        .unwrap();
    for token in [None, Some(" \t "), Some("external-refresh-private")] {
        assert!(
            journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account)
                .unwrap_err()
                .starts_with("ACCOUNT_ONBOARDING_REAUTH_REQUIRED")
        );
        let id = journal::begin_oauth_with_store(&store, &paths, &secrets, account).unwrap();
        let mut tokens = oauth_tokens();
        tokens.refresh_token = token.map(str::to_owned);
        journal::finish_oauth_with_store(&store, &paths, &secrets, account, id, &tokens).unwrap();
    }
    let id = journal::begin_oauth_with_store(&store, &paths, &secrets, account).unwrap();
    journal::finish_oauth_with_store(&store, &paths, &secrets, account, id, &oauth_tokens())
        .unwrap();
    assert!(journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account).is_ok());
}

#[test]
fn onboarding_aborted_unknown_refresh_cannot_replay_until_replaced() {
    let (_temp, paths, store, config, secrets) = setup();
    secrets.crash.set(false);
    let account = config.account_id;
    let refresh = CredentialTarget::new(account, CredentialKind::OAuthRefresh);
    secrets
        .set_secret(&refresh, "original-refresh-private")
        .unwrap();
    let code = journal::begin_oauth_with_store(&store, &paths, &secrets, account).unwrap();
    let mut intent = journal_io::require_intent(&paths, account, code).unwrap();
    journal::abort(&store, &paths, &secrets, &mut intent).unwrap();

    let (id, _) =
        journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account).unwrap();
    let mut intent = journal_io::require_intent(&paths, account, id).unwrap();
    secrets.fail_delete_staged.set(true);
    assert!(journal::abort(&store, &paths, &secrets, &mut intent).is_err());
    drop(store);
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let mut intent = journal_io::require_intent(&paths, account, id).unwrap();
    journal::resume(&store, &paths, &secrets, &mut intent).unwrap();
    let assert_blocked = || {
        assert!(
            journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account)
                .unwrap_err()
                .starts_with("ACCOUNT_ONBOARDING_REAUTH_REQUIRED")
        );
    };
    assert_blocked();
    assert_eq!(
        secrets.get_secret(&refresh).unwrap().as_deref(),
        Some("original-refresh-private")
    );

    let code = journal::begin_oauth_with_store(&store, &paths, &secrets, account).unwrap();
    assert!(
        journal::settle_oauth_failure_with_store(
            &paths,
            &secrets,
            account,
            code,
            &definite_oauth_rejection(),
        )
        .unwrap()
    );
    assert_blocked();

    let code = journal::begin_oauth_with_store(&store, &paths, &secrets, account).unwrap();
    let mut tokens = oauth_tokens();
    tokens.refresh_token = None;
    journal::finish_oauth_with_store(&store, &paths, &secrets, account, code, &tokens).unwrap();
    assert_blocked();

    let code = journal::begin_oauth_with_store(&store, &paths, &secrets, account).unwrap();
    tokens.refresh_token = Some("replacement-refresh-private".into());
    journal::finish_oauth_with_store(&store, &paths, &secrets, account, code, &tokens).unwrap();
    let (_, allowed) =
        journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account).unwrap();
    assert_eq!(allowed, "replacement-refresh-private");
}

#[test]
fn onboarding_legacy_blank_staged_refresh_does_not_replace_live_token() {
    let (_temp, paths, store, config, secrets) = setup();
    secrets.crash.set(false);
    let account = config.account_id;
    let kind = CredentialKind::OAuthRefresh;
    let target = CredentialTarget::new(account, kind);
    secrets
        .set_secret(&target, "original-refresh-private")
        .unwrap();
    let (id, _) =
        journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account).unwrap();
    let mut intent = journal_io::require_intent(&paths, account, id).unwrap();
    let mut staged = super::journal_secrets::read(&secrets, &intent, kind).unwrap();
    staged.next = Some(" \t ".into());
    super::journal_secrets::write(&secrets, &intent, kind, &staged).unwrap();

    journal::abort(&store, &paths, &secrets, &mut intent).unwrap();
    assert_eq!(
        secrets.get_secret(&target).unwrap().as_deref(),
        Some("original-refresh-private")
    );
    assert!(
        journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account)
            .unwrap_err()
            .starts_with("ACCOUNT_ONBOARDING_REAUTH_REQUIRED")
    );
}

#[test]
fn onboarding_definite_oauth_rejection_cleans_only_its_own_staging() {
    let (_temp, paths, store, config, secrets) = setup();
    secrets.crash.set(false);
    let account = config.account_id;
    for (kind, previous) in [
        (CredentialKind::OAuthAccess, "previous-access-private"),
        (CredentialKind::OAuthRefresh, "previous-refresh-private"),
    ] {
        secrets
            .set_secret(&CredentialTarget::new(account, kind), previous)
            .unwrap();
    }
    let live = secrets.values.borrow().clone();
    let (id, _) =
        journal::begin_oauth_refresh_with_store(&store, &paths, &secrets, account).unwrap();
    assert!(
        journal::settle_oauth_failure_with_store(
            &paths,
            &secrets,
            account,
            Uuid::new_v4(),
            &definite_oauth_rejection()
        )
        .is_err()
    );
    assert_eq!(
        journal_io::require_intent(&paths, account, id)
            .unwrap()
            .phase,
        "oauth_network"
    );
    assert!(
        journal::settle_oauth_failure_with_store(
            &paths,
            &secrets,
            account,
            id,
            &definite_oauth_rejection()
        )
        .unwrap()
    );
    assert!(journal_io::load(&paths, account).unwrap().is_none());
    assert_eq!(*secrets.values.borrow(), live);
    assert_minimal_receipt(&paths, account);
    assert!(journal::begin_oauth_with_store(&store, &paths, &secrets, account).is_ok());
}

#[test]
fn onboarding_definite_oauth_rejection_resumes_local_cleanup_after_failure() {
    let (_temp, paths, store, config, secrets) = setup();
    secrets.crash.set(false);
    let account = config.account_id;
    let id = journal::begin_oauth_with_store(&store, &paths, &secrets, account).unwrap();
    secrets.fail_delete_staged.set(true);
    assert!(
        journal::settle_oauth_failure_with_store(
            &paths,
            &secrets,
            account,
            id,
            &definite_oauth_rejection()
        )
        .is_err()
    );
    drop(store);
    let reopened = MailboxStore::open_app_database(&paths).unwrap();
    let mut intent = journal_io::require_intent(&paths, account, id).unwrap();
    assert_eq!(intent.phase, "aborted");
    assert!(
        journal::finish_oauth_with_store(&reopened, &paths, &secrets, account, id, &oauth_tokens())
            .is_err()
    );
    journal::resume(&reopened, &paths, &secrets, &mut intent).unwrap();
    assert!(journal_io::load(&paths, account).unwrap().is_none());
    assert!(
        secrets
            .get_secret(&CredentialTarget::new(
                account,
                CredentialKind::OAuthRefresh
            ))
            .unwrap()
            .is_none()
    );
    assert_minimal_receipt(&paths, account);
}
