use super::journal_receipt::{CompletedReceipt, ResolvedRecord};
use super::*;
use super::{journal_io as io, journal_secrets as creds};

#[path = "journal_retry.rs"]
mod retry;
pub(super) use retry::recover_interrupted_microsoft_refresh;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct Intent {
    pub(super) version: u8,
    pub(super) id: Uuid,
    pub(super) account: Account,
    pub(super) original_config: Option<AccountServerConfig>,
    pub(super) target_config: Option<AccountServerConfig>,
    pub(super) receive_only: bool,
    pub(super) original_receive_only: bool,
    pub(super) kinds: Vec<CredentialKind>,
    pub(super) phase: String,
    pub(super) kind: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    oauth_code_exchange: bool,
}

fn begin(
    store: &MailboxStore,
    paths: &AppPaths,
    account: Uuid,
    target: Option<&AccountServerConfig>,
    receive_only: bool,
    kinds: Vec<CredentialKind>,
) -> Result<Intent, String> {
    io::require_clear(paths, account)?;
    let account = store
        .account_by_id(account)
        .map_err(|_| "ACCOUNT_ONBOARDING_DATABASE_FAILED")?
        .ok_or("ACCOUNT_NOT_FOUND")?;
    if account.status == AccountStatus::PendingCleanup {
        return Err("ACCOUNT_PENDING_CLEANUP".into());
    }
    let intent = Intent {
        version: 1,
        id: Uuid::new_v4(),
        original_config: store
            .account_server_config(account.id)
            .map_err(|_| "ACCOUNT_ONBOARDING_DATABASE_FAILED")?,
        original_receive_only: store
            .is_account_receive_only(account.id)
            .map_err(|_| "ACCOUNT_ONBOARDING_DATABASE_FAILED")?,
        account,
        target_config: target.cloned(),
        receive_only,
        kinds,
        phase: "staging".into(),
        kind: if target.is_some() {
            "password"
        } else {
            "oauth"
        }
        .into(),
        oauth_code_exchange: false,
    };
    io::save(paths, &intent, true)?;
    Ok(intent)
}

pub(super) fn activate(
    store: &MailboxStore,
    paths: &AppPaths,
    secrets: &impl SecretStore,
    config: &AccountServerConfig,
    receive_only: bool,
    values: &[(CredentialKind, &str)],
) -> Result<(), String> {
    let _guard = io::guard();
    let mut intent = begin(
        store,
        paths,
        config.account_id,
        Some(config),
        receive_only,
        values.iter().map(|(kind, _)| *kind).collect(),
    )?;
    creds::stage(secrets, &intent, values, None)?;
    intent.phase = "ready".into();
    io::save(paths, &intent, false)?;
    resume(store, paths, secrets, &mut intent)
}

pub(crate) fn begin_oauth_onboarding(account: Uuid) -> Result<Uuid, String> {
    require_app_unlocked()?;
    let paths = AppPaths::default_paths().map_err(|_| "ACCOUNT_ONBOARDING_PATH_FAILED")?;
    let store = open_mailbox_store_for_command(&paths)?;
    let _guard = io::guard();
    begin_oauth_with_store(&store, &paths, &AppSecretStore, account)
}

pub(crate) fn begin_oauth_refresh(
    account: Uuid,
    provider: mailbox_core::OAuthProvider,
) -> Result<(Uuid, String), String> {
    require_app_unlocked()?;
    let paths = AppPaths::default_paths().map_err(|_| "ACCOUNT_ONBOARDING_PATH_FAILED")?;
    let store = open_mailbox_store_for_command(&paths)?;
    let _guard = io::guard();
    AppSecretStore
        .with_exclusive(|| {
            if provider == mailbox_core::OAuthProvider::Microsoft {
                recover_interrupted_microsoft_refresh(&store, &paths, &AppSecretStore, account)?;
            }
            begin_oauth_refresh_with_store(&store, &paths, &AppSecretStore, account)
        })
        .map_err(|_| "ACCOUNT_ONBOARDING_KEYRING_LOCK_FAILED")?
}

pub(super) fn begin_oauth_refresh_with_store(
    store: &MailboxStore,
    paths: &AppPaths,
    secrets: &impl SecretStore,
    account: Uuid,
) -> Result<(Uuid, String), String> {
    io::require_clear(paths, account)?;
    let reauth_required = "ACCOUNT_ONBOARDING_REAUTH_REQUIRED: 上次刷新结果未知，请重新授权账户";
    if io::has_legacy_oauth_refresh_block(paths, account)? {
        return Err(reauth_required.into());
    }
    let refresh = secrets
        .get_secret(&CredentialTarget::new(
            account,
            CredentialKind::OAuthRefresh,
        ))
        .map_err(|_| "ACCOUNT_ONBOARDING_KEYRING_READ_FAILED")?
        .filter(|value| !value.trim().is_empty())
        .ok_or("OAUTH_REFRESH_TOKEN_MISSING: 请重新授权账户")?;
    if creds::is_oauth_refresh_blocked(secrets, account, &refresh)? {
        return Err(reauth_required.into());
    }
    let id = begin_oauth_request(store, paths, secrets, account, Some(&refresh))?;
    Ok((id, refresh))
}

pub(super) fn begin_oauth_with_store(
    store: &MailboxStore,
    paths: &AppPaths,
    secrets: &impl SecretStore,
    account: Uuid,
) -> Result<Uuid, String> {
    begin_oauth_request(store, paths, secrets, account, None)
}

fn begin_oauth_request(
    store: &MailboxStore,
    paths: &AppPaths,
    secrets: &impl SecretStore,
    account: Uuid,
    previous_refresh: Option<&str>,
) -> Result<Uuid, String> {
    let mut intent = begin(
        store,
        paths,
        account,
        None,
        false,
        vec![CredentialKind::OAuthRefresh, CredentialKind::OAuthAccess],
    )?;
    creds::stage(secrets, &intent, &[], previous_refresh)?;
    intent.oauth_code_exchange = previous_refresh.is_none();
    intent.phase = "oauth_network".into();
    io::save(paths, &intent, false)?;
    Ok(intent.id)
}

pub(crate) fn finish_oauth_onboarding(
    account: Uuid,
    id: Uuid,
    tokens: mailbox_core::OAuthTokenSet,
) -> Result<OAuthTokenWriteDto, String> {
    let paths = AppPaths::default_paths().map_err(|_| "ACCOUNT_ONBOARDING_PATH_FAILED")?;
    let _guard = io::guard();
    let expires_in = tokens.expires_in;
    let refresh_token_stored = tokens.refresh_token.is_some();
    let mut intent = stage_oauth(&paths, &AppSecretStore, account, id, tokens)?;
    // 已取得的新 token 必须先暂存，之后 DB 打不开或应用锁定仍可恢复。
    let store = open_mailbox_store_for_command(&paths)?;
    if crate::app_lock_blocks_background_work() {
        return Err("APP_LOCKED: token 已安全暂存，请解锁后继续".into());
    }
    resume(&store, &paths, &AppSecretStore, &mut intent)?;
    crate::sync_commands::mark_oauth_token_fresh(account, expires_in);
    Ok(OAuthTokenWriteDto {
        account_id: account.to_string(),
        access_token_stored: true,
        refresh_token_stored,
        expires_in,
    })
}

pub(crate) fn settle_oauth_failure(
    account: Uuid,
    id: Uuid,
    error: &mailbox_core::AppError,
) -> Result<bool, String> {
    let paths = AppPaths::default_paths().map_err(|_| "ACCOUNT_ONBOARDING_PATH_FAILED")?;
    let _guard = io::guard();
    settle_oauth_failure_with_store(&paths, &AppSecretStore, account, id, error)
}

pub(super) fn settle_oauth_failure_with_store(
    paths: &AppPaths,
    secrets: &impl SecretStore,
    account: Uuid,
    id: Uuid,
    error: &mailbox_core::AppError,
) -> Result<bool, String> {
    if !mailbox_core::is_definitive_oauth_token_rejection(error)
        && !oauth_refresh_was_not_sent(error)
    {
        return Ok(false);
    }
    let mut intent = oauth_network_intent(paths, account, id)?;
    for &kind in &intent.kinds {
        if creds::read(secrets, &intent, kind)?.next.is_some() {
            return Err("ACCOUNT_ONBOARDING_CONFLICT: 已暂存返回的令牌，请继续恢复".into());
        }
    }
    // 明确无新凭据，提交本地终态后只回收本意图的暂存槽。
    intent.phase = "aborted".into();
    io::save(paths, &intent, false)?;
    clean(paths, secrets, &intent)?;
    Ok(true)
}

pub(crate) fn oauth_refresh_was_not_sent(error: &mailbox_core::AppError) -> bool {
    mailbox_core::oauth_request_was_not_sent(error)
        || matches!(error, mailbox_core::AppError::Internal { code, .. } if code == "OAUTH_WORKER_START_FAILED")
}

fn oauth_network_intent(paths: &AppPaths, account: Uuid, id: Uuid) -> Result<Intent, String> {
    let intent = io::require_intent(paths, account, id)?;
    if intent.kind != "oauth" || intent.phase != "oauth_network" {
        return Err("ACCOUNT_ONBOARDING_CONFLICT: 接入记录已离开 OAuth 网络阶段".into());
    }
    Ok(intent)
}

#[cfg(test)]
pub(super) fn finish_oauth_with_store(
    store: &MailboxStore,
    paths: &AppPaths,
    secrets: &impl SecretStore,
    account: Uuid,
    id: Uuid,
    tokens: &mailbox_core::OAuthTokenSet,
) -> Result<(), String> {
    let mut intent = stage_oauth(paths, secrets, account, id, tokens.clone())?;
    resume(store, paths, secrets, &mut intent)
}

fn stage_oauth(
    paths: &AppPaths,
    secrets: &impl SecretStore,
    account: Uuid,
    id: Uuid,
    tokens: mailbox_core::OAuthTokenSet,
) -> Result<Intent, String> {
    let mut intent = oauth_network_intent(paths, account, id)?;
    // 在任何 live 写入/状态检查前先保全已返回的轮换 refresh，再保存 access。
    for (kind, next) in [
        (CredentialKind::OAuthRefresh, tokens.refresh_token),
        (CredentialKind::OAuthAccess, Some(tokens.access_token)),
    ] {
        let mut saved = creds::read(secrets, &intent, kind)?;
        saved.next = next;
        creds::write(secrets, &intent, kind, &saved)?;
    }
    intent.phase = "ready".into();
    io::save(paths, &intent, false)?;
    Ok(intent)
}

fn check_account(store: &MailboxStore, intent: &Intent) -> Result<bool, String> {
    let current = store
        .account_by_id(intent.account.id)
        .map_err(|_| "ACCOUNT_ONBOARDING_DATABASE_FAILED")?
        .ok_or("ACCOUNT_ONBOARDING_ACCOUNT_REMOVED")?;
    let config = store
        .account_server_config(intent.account.id)
        .map_err(|_| "ACCOUNT_ONBOARDING_DATABASE_FAILED")?;
    let mut activated = intent.account.clone();
    activated.status = AccountStatus::Active;
    let receive_only = store
        .is_account_receive_only(current.id)
        .map_err(|_| "ACCOUNT_ONBOARDING_DATABASE_FAILED")?;
    let committed = intent.target_config.is_some()
        && current == activated
        && config == intent.target_config
        && receive_only == intent.receive_only;
    let mut identity = current.clone();
    identity.status = intent.account.status;
    // 收信错误可把 Active 改为 NeedsAuth；这不代表用户更换了身份。
    // PendingCleanup 必须拒绝；配置及身份字段仍须匹配快照。
    if current.status == AccountStatus::PendingCleanup
        || (!committed
            && (identity != intent.account
                || config != intent.original_config
                || receive_only != intent.original_receive_only))
    {
        return Err("ACCOUNT_ONBOARDING_CONFLICT: 账户信息已变化，禁止旧接入覆盖".into());
    }
    Ok(committed)
}

fn has_commit_proof(intent: &Intent) -> bool {
    intent.account.status != AccountStatus::Active
        || intent.original_config != intent.target_config
        || intent.original_receive_only != intent.receive_only
}

fn require_committed_credentials(
    secrets: &impl SecretStore,
    intent: &Intent,
) -> Result<(), String> {
    if !creds::complete(secrets, intent)? {
        return Err(
            "ACCOUNT_ONBOARDING_CONFLICT: 数据库已有提交证据但凭据已变化，禁止旧接入覆盖或回滚"
                .into(),
        );
    }
    Ok(())
}

pub(super) fn resume(
    store: &MailboxStore,
    paths: &AppPaths,
    secrets: &impl SecretStore,
    intent: &mut Intent,
) -> Result<(), String> {
    if matches!(
        intent.phase.as_str(),
        "committed" | "aborted" | "aborted_recoverable"
    ) {
        return clean(paths, secrets, intent);
    }
    if intent.phase == "oauth_network" {
        return Err("ACCOUNT_ONBOARDING_REAUTH_REQUIRED: 网络结果未知，请中止后重新授权；不会回滚 refresh token".into());
    }
    if intent.kind == "oauth" && intent.phase == "staging" {
        return Err("ACCOUNT_ONBOARDING_OAUTH_NOT_STARTED: 未发出授权请求，请中止后重试".into());
    }
    if intent.phase == "aborting" {
        return abort(store, paths, secrets, intent);
    }
    if check_account(store, intent)? && has_commit_proof(intent) {
        require_committed_credentials(secrets, intent)?;
        intent.phase = "committed".into();
        io::save(paths, intent, false)?;
        return clean(paths, secrets, intent);
    }
    intent.phase = "applying".into();
    io::save(paths, intent, false)?;
    if creds::apply(secrets, intent, false, false)? {
        io::clear_oauth_refresh_block(paths, intent.account.id)?;
    }
    if let Some(config) = &intent.target_config {
        store
            .activate_prepared_account(config, intent.receive_only)
            .map_err(|_| "ACCOUNT_ONBOARDING_DATABASE_FAILED")?;
    }
    #[cfg(test)]
    super::journal_tests::crash_after_commit();
    intent.phase = "committed".into();
    io::save(paths, intent, false)?;
    clean(paths, secrets, intent)
}

pub(super) fn abort(
    store: &MailboxStore,
    paths: &AppPaths,
    secrets: &impl SecretStore,
    intent: &mut Intent,
) -> Result<(), String> {
    if matches!(
        intent.phase.as_str(),
        "committed" | "aborted" | "aborted_recoverable"
    ) {
        return clean(paths, secrets, intent);
    }
    let staging = intent.phase == "staging";
    let committed = !staging && check_account(store, intent)?;
    if committed && has_commit_proof(intent) {
        require_committed_credentials(secrets, intent)?;
    }
    if committed && creds::complete(secrets, intent)? {
        // SQLite 已提交但 journal 尚未落终态：只能完成清理，不能倒回成功身份。
        intent.phase = "committed".into();
    } else {
        check_account(store, intent)?;
        // 历史未决记录无法区分刷新和授权码，因此按可能已经发送刷新处理。
        if intent.phase == "oauth_network" && !intent.oauth_code_exchange {
            let account = intent.account.id;
            match creds::read(secrets, intent, CredentialKind::OAuthRefresh) {
                Ok(saved) if saved.next.is_some() => {}
                Ok(saved) => {
                    if let Some(previous) = saved.previous.filter(|value| !value.trim().is_empty())
                    {
                        creds::block_current_oauth_refresh(secrets, account, &previous)?;
                    } else {
                        io::block_legacy_oauth_refresh(paths, account)?;
                    }
                }
                Err(error) if error.starts_with("ACCOUNT_ONBOARDING_SECRET_MISSING") => {
                    io::block_legacy_oauth_refresh(paths, account)?;
                }
                Err(error) => return Err(error),
            }
        }
        // staging 尚未开始 live 写入，直接落终态，避免中途崩溃丢失这个判据。
        intent.phase = if staging {
            "aborted"
        } else {
            intent.phase = "aborting".into();
            io::save(paths, intent, false)?;
            if intent.kind == "oauth" {
                // 已返回的 refresh 只向前保全。
                if creds::apply(secrets, intent, false, true)? {
                    io::clear_oauth_refresh_block(paths, intent.account.id)?;
                }
                "aborted_recoverable"
            } else {
                creds::apply(secrets, intent, true, false)?;
                "aborted"
            }
        }
        .into();
    }
    io::save(paths, intent, false)?;
    clean(paths, secrets, intent)
}

pub(super) fn handle(
    store: &MailboxStore,
    paths: &AppPaths,
    secrets: &impl SecretStore,
    account: Uuid,
    id: Uuid,
    aborting: bool,
) -> Result<CompletedReceipt, String> {
    match io::resolve(paths, account, id)? {
        ResolvedRecord::Completed(receipt) => Ok(receipt),
        ResolvedRecord::Pending(mut intent) => {
            if aborting {
                abort(store, paths, secrets, &mut intent)?;
            } else {
                resume(store, paths, secrets, &mut intent)?;
            }
            Ok(CompletedReceipt::from_intent(&intent))
        }
    }
}

fn clean(paths: &AppPaths, secrets: &impl SecretStore, intent: &Intent) -> Result<(), String> {
    creds::clean(secrets, intent)?;
    io::save_receipt(paths, intent)?;
    match std::fs::remove_file(io::path(paths, intent.account.id)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("ACCOUNT_ONBOARDING_CLEANUP_FAILED".into()),
    }
}
