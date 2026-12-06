use super::*;

/// SMTP 撰写路径只接受真正具备 SMTP 的协议。
/// `TempEmail` 由 `compose_send` 提前分流到 `temp_mail_send`，不应再进入本函数。
pub(crate) fn require_smtp_compose_account(account: &Account) -> Result<(), String> {
    match account.protocol {
        ProtocolKind::ImapSmtp | ProtocolKind::Pop3Smtp | ProtocolKind::Exchange => Ok(()),
        ProtocolKind::TempEmail => {
            Err("内部错误：临时邮箱应走 temp_mail_send，不应进入 SMTP 路径。".to_owned())
        }
        ProtocolKind::Jmap => Err(format!(
            "账户 {} 协议为 JMAP，当前 compose_send 仅支持 IMAP/SMTP/Exchange。",
            account.email
        )),
    }
}

/// 共享 SMTP 发送：按账户加载 server config + keyring 凭据，经只读策略校验后发送预构造草稿。
#[cfg(test)]
pub(crate) async fn smtp_send_for_account(
    account_id: Uuid,
    draft: OutboundMessage,
) -> Result<String, String> {
    smtp_send_for_account_with_id(
        account_id,
        draft,
        mailbox_backends::generate_rfc822_message_id(),
    )
    .await
}

pub(crate) async fn smtp_send_for_account_with_id(
    account_id: Uuid,
    draft: OutboundMessage,
    rfc822_id: String,
) -> Result<String, String> {
    crate::network_policy::require_network_access_str()?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let account = store
        .account_by_id(account_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("account not found: {account_id}"))?;
    require_account_send_enabled(&store, &account)?;
    // 与 compose_send 同一发送前校验：后台/规则/定时路径同样受 active 与附件上限约束。
    preflight_compose_send(&account, &config, &draft)?;
    if account.protocol == ProtocolKind::Exchange {
        let prepared = ews_send_prepare(&store, &account, &draft, Some(&rfc822_id))?;
        return ews_send_prepared(prepared)
            .await
            .map_err(|_| "COMPOSE_OUTCOME_UNKNOWN: EWS 未确认发送结果".to_owned());
    }
    let (smtp_config, auth, kind) = prepare_direct_smtp(&store, &account)?;
    crate::platform::spawn_blocking(move || {
        smtp_send_with_resolved_secret(&smtp_config, &auth, kind, &draft, Some(&rfc822_id))
    })
    .await
    .map_err(|_| "COMPOSE_OUTCOME_UNKNOWN: SMTP 发送任务中断".to_owned())?
}

pub(crate) fn prepare_direct_smtp(
    store: &MailboxStore,
    account: &Account,
) -> Result<(SmtpConnectionConfig, SmtpBackendAuth, SmtpSecretKind), String> {
    let account_id = account.id;
    let server_config = store
        .account_server_config(account_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("server config missing for account {account_id}"))?;
    let resolved = resolve_smtp_secret_for_account_with(account_id, Some(account))?;
    let auth = smtp_auth_for_account(account, &server_config, &resolved.secret);
    let smtp_config = SmtpConnectionConfig {
        host: server_config.outgoing.host.clone(),
        port: server_config.outgoing.port,
        security: server_config.outgoing.security,
        timeout: Duration::from_secs(30),
    };
    Ok((smtp_config, auth, resolved.kind))
}

/// SMTP 凭据形态：密码/授权码，或 OAuth access token（SMTP XOAUTH2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SmtpSecretKind {
    /// PLAIN/LOGIN 密码或应用专用密码。
    Password,
    /// `AUTH XOAUTH2` 的 Bearer access token。
    OAuthAccessToken,
}

/// 解析后的 SMTP 凭据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedSmtpSecret {
    /// 密码或 access token。
    pub(crate) secret: String,
    /// 凭据种类。
    pub(crate) kind: SmtpSecretKind,
}

/// 解析账户 SMTP 凭据：优先 OAuth access（Outlook/Gmail 雷鸟登录），再 Smtp/Imap 密码。
/// 若提供 `account` 且为 OAuth，会先 refresh 换新 access。
///
/// # Errors
///
/// keyring 不可用或三类凭据均缺失时返回错误。
pub(crate) fn resolve_smtp_secret_for_account_with(
    account_id: Uuid,
    account: Option<&Account>,
) -> Result<ResolvedSmtpSecret, String> {
    let secrets = AppSecretStore;
    if let Some(account) = account
        && let Some(token) =
            crate::sync_commands::refresh_oauth_access_if_possible(account_id, account)
    {
        return Ok(ResolvedSmtpSecret {
            secret: token,
            kind: SmtpSecretKind::OAuthAccessToken,
        });
    }
    // OAuth 账户：雷鸟登录只写 oauth_access/refresh，没有 smtp_password。
    if let Some(token) = secrets
        .get_secret(&CredentialTarget::new(
            account_id,
            CredentialKind::OAuthAccess,
        ))
        .map_err(|error| error.to_string())?
        .filter(|value| !value.trim().is_empty())
    {
        return Ok(ResolvedSmtpSecret {
            secret: token,
            kind: SmtpSecretKind::OAuthAccessToken,
        });
    }
    if let Some(password) = secrets
        .get_secret(&CredentialTarget::new(
            account_id,
            CredentialKind::SmtpPassword,
        ))
        .map_err(|error| error.to_string())?
        .filter(|value| !value.trim().is_empty())
    {
        return Ok(ResolvedSmtpSecret {
            secret: password,
            kind: SmtpSecretKind::Password,
        });
    }
    if let Some(password) = secrets
        .get_secret(&CredentialTarget::new(
            account_id,
            CredentialKind::ImapPassword,
        ))
        .map_err(|error| error.to_string())?
        .filter(|value| !value.trim().is_empty())
    {
        return Ok(ResolvedSmtpSecret {
            secret: password,
            kind: SmtpSecretKind::Password,
        });
    }
    Err(format!(
        "missing smtp secret for account {account_id}（OAuth 账户请先完成浏览器授权；密码账户请填写 SMTP/IMAP 密码）"
    ))
}

/// 按凭据种类发送：OAuth 走 XOAUTH2，否则走密码 SMTP。
pub(crate) fn smtp_send_with_resolved_secret(
    smtp_config: &SmtpConnectionConfig,
    auth: &SmtpBackendAuth,
    kind: SmtpSecretKind,
    draft: &OutboundMessage,
    rfc822_message_id: Option<&str>,
) -> Result<String, String> {
    crate::network_policy::require_network_access_str()?;
    let client = SmtpClient::new(smtp_config.clone());
    let message_id =
        rfc822_message_id.map_or_else(mailbox_backends::generate_rfc822_message_id, str::to_owned);
    let result = match kind {
        SmtpSecretKind::OAuthAccessToken => {
            client.send_message_xoauth2_with_id(&auth.username, &auth.secret, draft, &message_id)
        }
        SmtpSecretKind::Password => client.send_message_with_id(
            &SmtpAuth {
                username: &auth.username,
                secret: &auth.secret,
            },
            draft,
            &message_id,
        ),
    };
    result.map_err(|error| error.to_string())
}

pub(crate) fn smtp_auth_for_account(
    account: &Account,
    server_config: &AccountServerConfig,
    secret: &str,
) -> SmtpBackendAuth {
    SmtpBackendAuth {
        username: server_config
            .outgoing_username
            .as_deref()
            .or(server_config.incoming_username.as_deref())
            .unwrap_or(&account.email)
            .to_owned(),
        secret: secret.to_owned(),
    }
}
