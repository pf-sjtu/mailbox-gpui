// 从 sync_commands.rs 拆出的 helper。
#![allow(clippy::too_many_lines)]
#[allow(clippy::wildcard_imports)]
use super::*;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
    time::Instant,
};

const OAUTH_REFRESH_REUSE_WINDOW: Duration = Duration::from_mins(45);
const OAUTH_REJECTED_RETRY_WINDOW: Duration = Duration::from_hours(1);
static OAUTH_REFRESH_GATES: OnceLock<Mutex<HashMap<Uuid, Arc<Mutex<()>>>>> = OnceLock::new();
static OAUTH_REUSE_UNTIL: OnceLock<Mutex<HashMap<Uuid, Instant>>> = OnceLock::new();

pub(crate) struct ResolvedImapCredentials {
    pub(crate) secret: String,
    pub(crate) secret_kind: ImapAuthKind,
}

pub(crate) fn load_account(store: &MailboxStore, account_id: Uuid) -> Result<Account, String> {
    store
        .account_by_id(account_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("account not found: {account_id}"))
}

/// 读取账户服务器配置；若本地表为空（历史账户未持久化 `server_config`），
/// 用内置 provider catalog 按 email 域名推断默认 IMAP/SMTP 并 upsert 回数据库，
/// 让旧账户能直接复用 revalidate / 同步链路。
///
/// `TempEmail` / JMAP 等非 IMAP 账户禁止走此路径（避免误报 “server config missing”）。
pub(crate) fn load_or_infer_server_config(
    store: &MailboxStore,
    account: &Account,
) -> Result<AccountServerConfig, String> {
    match account.protocol {
        ProtocolKind::ImapSmtp | ProtocolKind::Pop3Smtp | ProtocolKind::Exchange => {}
        ProtocolKind::TempEmail => {
            return Err(format!(
                "账户 {} 是临时邮箱（TempEmail），无 IMAP/SMTP server config；请用临时邮箱同步/发送路径。",
                account.email
            ));
        }
        ProtocolKind::Jmap => {
            return Err(format!(
                "账户 {} 协议 Jmap 不支持 IMAP server config 推断。",
                account.email
            ));
        }
    }
    if let Some(config) = store
        .account_server_config(account.id)
        .map_err(|error| error.to_string())?
    {
        return Ok(config);
    }
    let inferred = infer_server_config(account)?;
    store
        .upsert_account_server_config(&inferred)
        .map_err(|error| error.to_string())?;
    Ok(inferred)
}

// 历史账户未保存 server_config：先从内置 provider catalog 推断，调用方选择是否写入。
pub(super) fn infer_server_config(account: &Account) -> Result<AccountServerConfig, String> {
    let catalog = mailbox_core::ProviderCatalog::built_in().map_err(|error| error.to_string())?;
    let resolution = catalog
        .resolve_imap_smtp(&account.email, &MailServerOverrides::default())
        .map_err(|error| error.to_string())?;
    Ok(AccountServerConfig {
        account_id: account.id,
        source: "inferred_builtin".to_owned(),
        domain: resolution.domain.clone(),
        incoming: resolution.incoming,
        outgoing: resolution.outgoing,
        auth_hint: resolution.auth_hint,
        incoming_username: None,
        outgoing_username: None,
    })
}

pub(crate) fn login_username(account: &Account, server_config: &AccountServerConfig) -> String {
    server_config
        .incoming_username
        .clone()
        .unwrap_or_else(|| account.email.clone())
}

pub(crate) fn mark_oauth_token_fresh(account_id: Uuid, expires_in: Option<u64>) {
    let reuse = expires_in.map_or(Duration::from_mins(1), |seconds| {
        Duration::from_secs(seconds.saturating_sub(60)).min(OAUTH_REFRESH_REUSE_WINDOW)
    });
    let _ = OAUTH_REUSE_UNTIL
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .map(|mut cache| cache.insert(account_id, Instant::now() + reuse));
}

fn backoff_rejected_oauth_refresh(account_id: Uuid, started: Instant) {
    if let Ok(mut cache) = OAUTH_REUSE_UNTIL
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        && cache.get(&account_id).is_none_or(|until| *until <= started)
    {
        // 保留可能在此拒绝结果之后已完成的交互授权刷新记录。
        cache.insert(account_id, Instant::now() + OAUTH_REJECTED_RETRY_WINDOW);
    }
}

#[cfg(test)]
#[test]
fn oauth_rejection_backoff_keeps_a_newer_reuse_deadline() {
    let account_id = Uuid::new_v4();
    let started = Instant::now();
    let cache = OAUTH_REUSE_UNTIL.get_or_init(|| Mutex::new(HashMap::new()));
    let newer = started + Duration::from_mins(5);
    cache.lock().unwrap().insert(account_id, newer);
    backoff_rejected_oauth_refresh(account_id, started);
    assert_eq!(cache.lock().unwrap().get(&account_id), Some(&newer));
    cache.lock().unwrap().insert(account_id, started);
    backoff_rejected_oauth_refresh(account_id, started);
    let deadline = cache.lock().unwrap().remove(&account_id).unwrap();
    assert!(deadline >= started + OAUTH_REJECTED_RETRY_WINDOW);
}

fn stored_oauth_access(secrets: &impl SecretStore, account_id: Uuid) -> Option<String> {
    secrets
        .get_secret(&CredentialTarget::new(
            account_id,
            CredentialKind::OAuthAccess,
        ))
        .ok()
        .flatten()
        .filter(|token| !token.trim().is_empty())
}

fn oauth_worker_start_failure() -> mailbox_core::AppError {
    mailbox_core::AppError::Internal {
        code: "OAUTH_WORKER_START_FAILED".into(),
        message: "OAuth refresh worker could not start".into(),
        retryable: true,
    }
}

/// 若有 refresh token，向 provider 换新 access；只返回已提交到 keyring 的凭据。
///
/// Microsoft/Google access token 通常约 1 小时过期；**收信/读信前应调用本函数**，
/// 不能只依赖 keyring 里缓存的 access。若 refresh 本身被吊销/过期，必须用户交互重新授权，
/// 应用无法在无浏览器同意的情况下“自己登录”。
pub(crate) fn refresh_oauth_access_if_possible(
    account_id: Uuid,
    account: &Account,
) -> Option<String> {
    crate::network_policy::require_network_access().ok()?;
    if crate::runtime::diagnostic_uses_existing_oauth() {
        return None;
    }
    // 同一进程内把 refresh 串行化；锁内二次检查避免同时发起的 sync/body 请求
    // 为同一账户重复换 token。明确拒绝时按认证退避，未决响应由接入记录拦截。
    let refresh_gate = OAUTH_REFRESH_GATES
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .ok()?
        .entry(account_id)
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone();
    let _refresh_guard = refresh_gate.lock().ok()?;
    let secrets = AppSecretStore;
    let started = Instant::now();
    if OAUTH_REUSE_UNTIL
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .ok()?
        .get(&account_id)
        .is_some_and(|until| *until > started)
    {
        return stored_oauth_access(&secrets, account_id);
    }
    let email_lower = account.email.to_ascii_lowercase();
    let provider = if email_lower.contains("gmail")
        || email_lower.contains("googlemail")
        || email_lower.ends_with("@google.com")
    {
        mailbox_core::OAuthProvider::Google
    } else {
        // Outlook / Hotmail / Office365 / 其它默认 Microsoft（当前仅两家）
        mailbox_core::OAuthProvider::Microsoft
    };
    let client_id = match crate::account::resolve_oauth_client_id(provider, None) {
        Ok(id) => id,
        Err(_error) => {
            eprintln!("[oauth] resolve client_id failed; OAuth refresh skipped");
            return None;
        }
    };
    // 同一接入锁内读取最新 refresh，并在发起请求前持久化网络阶段。
    let (intent, refresh) = match crate::account::begin_oauth_refresh(account_id, provider) {
        Ok(attempt) => attempt,
        Err(error) => {
            if error.starts_with("ACCOUNT_ONBOARDING_PENDING") {
                eprintln!("[oauth] refresh waiting for account recovery");
            } else if error.starts_with("ACCOUNT_ONBOARDING_REAUTH_REQUIRED") {
                eprintln!("[oauth] refresh requires interactive authorization");
            } else {
                eprintln!("[oauth] refresh could not be started locally");
            }
            return None;
        }
    };
    // 收信路径已在 current-thread runtime 的 block_on 内运行；此处绝不能再
    // `Builder::new_current_thread().block_on`，否则 panic：
    // "Cannot start a runtime from within a runtime"。
    // 放到独立 OS 线程上建 runtime 换 token。
    let attempt = std::thread::Builder::new()
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_| oauth_worker_start_failure())?;
            rt.block_on(mailbox_core::refresh_oauth_token(
                provider,
                &client_id,
                &refresh,
                Duration::from_secs(30),
            ))
        })
        .map_err(|_| oauth_worker_start_failure())
        .and_then(|worker| {
            worker
                .join()
                .map_err(|_| mailbox_core::AppError::Internal {
                    code: "OAUTH_WORKER_PANICKED".into(),
                    message: "OAuth refresh worker did not return a result".into(),
                    retryable: true,
                })?
        });
    let tokens = match attempt {
        Ok(tokens) => tokens,
        Err(error) => {
            match crate::account::settle_oauth_failure(account_id, intent, &error) {
                Ok(true) if crate::account::oauth_refresh_was_not_sent(&error) => {
                    eprintln!("[oauth] refresh stopped before sending the request; retry allowed");
                }
                Ok(true) => {
                    backoff_rejected_oauth_refresh(account_id, started);
                    eprintln!("[oauth] provider rejected refresh; keeping existing access token");
                }
                Ok(false) => eprintln!("[oauth] refresh result unknown; keeping recovery record"),
                Err(_) => eprintln!("[oauth] refresh recovery record could not be finalized"),
            }
            return None;
        }
    };
    let access = tokens.access_token.clone();
    if crate::account::finish_oauth_onboarding(account_id, intent, tokens).is_ok() {
        return Some(access);
    }
    eprintln!("[oauth] refresh did not complete; using only the stored access token");
    stored_oauth_access(&secrets, account_id)
}

pub(crate) fn resolve_imap_credentials(
    account_id: Uuid,
) -> Result<ResolvedImapCredentials, String> {
    // OAuth 账户优先 access token（勿被历史 imap_password 抢先）
    if let Some(secret) = AppSecretStore
        .get_secret(&CredentialTarget::new(
            account_id,
            CredentialKind::OAuthAccess,
        ))
        .map_err(|error| error.to_string())?
        .filter(|s| !s.trim().is_empty())
    {
        return Ok(ResolvedImapCredentials {
            secret,
            secret_kind: ImapAuthKind::OAuthAccessToken,
        });
    }
    // 仅有 refresh、无 access 时也标为 OAuth，由调用方带 account 刷新
    if AppSecretStore
        .get_secret(&CredentialTarget::new(
            account_id,
            CredentialKind::OAuthRefresh,
        ))
        .map_err(|error| error.to_string())?
        .is_some_and(|s| !s.trim().is_empty())
    {
        return Ok(ResolvedImapCredentials {
            secret: String::new(),
            secret_kind: ImapAuthKind::OAuthAccessToken,
        });
    }
    if let Some(secret) = AppSecretStore
        .get_secret(&CredentialTarget::new(
            account_id,
            CredentialKind::ImapPassword,
        ))
        .map_err(|error| error.to_string())?
        .filter(|s| !s.trim().is_empty())
    {
        return Ok(ResolvedImapCredentials {
            secret,
            secret_kind: ImapAuthKind::Password,
        });
    }
    Err(format!(
        "IMAP_CREDENTIAL_MISSING: no stored password or OAuth token for account {account_id}"
    ))
}

/// 解析 IMAP 凭据；OAuth 账户会**优先 refresh 换新 access** 再返回，供收信/读信/校验共用。
pub(crate) fn resolve_imap_credentials_fresh(
    account_id: Uuid,
    account: &Account,
) -> Result<ResolvedImapCredentials, String> {
    let mut credentials = resolve_imap_credentials(account_id)?;
    if credentials.secret_kind == ImapAuthKind::OAuthAccessToken {
        if let Some(access) = refresh_oauth_access_if_possible(account_id, account) {
            credentials.secret = access;
        } else if credentials.secret.trim().is_empty() {
            return Err(format!(
                "OAUTH_REFRESH_FAILED: refresh token 无效或已吊销，请重新验证账户 {}",
                account.email
            ));
        }
        // 有旧 access 但 refresh 失败：仍返回旧 token，由 IMAP 再失败时暴露 AUTHENTICATE
    }
    Ok(credentials)
}

pub(crate) fn build_imap_client(
    account_id: Uuid,
    server_config: &AccountServerConfig,
    store: &MailboxStore,
) -> Result<AsyncImapClient, String> {
    let config = ImapConnectionConfig {
        account_id,
        host: server_config.incoming.host.clone(),
        port: server_config.incoming.port,
        security: server_config.incoming.security,
        timeout: NETWORK_TIMEOUT,
    };
    let proxy = load_imap_proxy_target(store, account_id)?;
    Ok(match proxy {
        Some(target) => AsyncImapClient::with_proxy(config, target),
        None => AsyncImapClient::new(config),
    })
}

pub(crate) fn validate_incoming_password(
    store: &MailboxStore,
    account: &Account,
    server: &AccountServerConfig,
    username: &str,
    secret: &str,
) -> Result<impl Future<Output = Result<(), String>> + Send + use<>, String> {
    crate::network_policy::require_network_access_str()?;
    let protocol = account.protocol;
    let account_id = account.id;
    let incoming = server.incoming.clone();
    let auth_hint = server.auth_hint.clone();
    let proxy = load_imap_proxy_target(store, account_id)?;
    let username = username.to_owned();
    let secret = secret.to_owned();
    Ok(async move {
        let validation = async {
            if protocol == ProtocolKind::Pop3Smtp {
                let config = mailbox_backends::Pop3ConnectionConfig {
                    account_id,
                    host: incoming.host,
                    port: incoming.port,
                    security: incoming.security,
                    timeout: NETWORK_TIMEOUT,
                };
                let client = match proxy {
                    Some(proxy) => mailbox_backends::Pop3Client::with_proxy(config, proxy),
                    None => mailbox_backends::Pop3Client::new(config),
                };
                client
                    .stat(&mailbox_backends::Pop3Auth {
                        username: &username,
                        secret: &secret,
                    })
                    .await?;
            } else {
                let config = ImapConnectionConfig {
                    account_id,
                    host: incoming.host,
                    port: incoming.port,
                    security: incoming.security,
                    timeout: NETWORK_TIMEOUT,
                };
                let client = match proxy {
                    Some(proxy) => AsyncImapClient::with_proxy(config, proxy),
                    None => AsyncImapClient::new(config),
                };
                client.validate_password(&username, &secret).await?;
            }
            Ok(())
        };
        tokio::time::timeout(NETWORK_TIMEOUT, validation)
            .await
            .map_err(|_| "INCOMING_PROBE_TIMEOUT: 收信验证超时".to_owned())?
            .map_err(|error| format_validation_error(&error, &auth_hint))
    })
}

pub(crate) fn load_imap_proxy_target(
    store: &MailboxStore,
    account_id: Uuid,
) -> Result<Option<ProxyTunnelTarget>, String> {
    let Some(proxy_config) = store
        .account_proxy_config(account_id)
        .map_err(|error| error.to_string())?
    else {
        return Ok(None);
    };
    if proxy_config.host.trim().is_empty() {
        return Ok(None);
    }
    let password = AppSecretStore
        .get_secret(&CredentialTarget::new(
            account_id,
            CredentialKind::ProxyPassword,
        ))
        .map_err(|error| error.to_string())?;
    Ok(Some(ProxyTunnelTarget {
        kind: proxy_config.kind,
        host: proxy_config.host,
        port: proxy_config.port,
        username: proxy_config.username,
        password,
    }))
}
