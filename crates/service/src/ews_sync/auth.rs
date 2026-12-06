use super::*;

pub(crate) const EWS_PAGE_SIZE: u32 = 80;

/// 把已解析的 IMAP/OAuth 凭据变成 EWS 鉴权。
pub(crate) fn ews_auth_from_resolved(
    username: String,
    creds: crate::sync_commands::ResolvedImapCredentials,
) -> Result<EwsAuth, String> {
    match creds.secret_kind {
        ImapAuthKind::OAuthAccessToken => {
            if creds.secret.trim().is_empty() {
                return Err(
                    "OAUTH_ACCESS_MISSING: Exchange OAuth 无可用 access token，请重新授权。"
                        .to_owned(),
                );
            }
            Ok(EwsAuth::Bearer {
                access_token: creds.secret,
            })
        }
        ImapAuthKind::Password => {
            if creds.secret.trim().is_empty() {
                return Err("Exchange 缺少密码凭据，请在设置中重新授权。".to_owned());
            }
            Ok(EwsAuth::Basic {
                username,
                password: creds.secret,
            })
        }
    }
}

/// 从 keyring 解析 EWS 鉴权：OAuth 账户走 Bearer（先 refresh），否则 Basic。
pub(crate) fn ews_auth_for_account(account: &Account, username: String) -> Result<EwsAuth, String> {
    let creds = crate::sync_commands::resolve_imap_credentials_fresh(account.id, account)?;
    ews_auth_from_resolved(username, creds)
}

/// 解析 EWS 端点与登录用户名（供正文 `GetItem` 复用）。
pub(crate) fn resolve_ews_endpoint_and_user_pub(
    store: &MailboxStore,
    account: &Account,
) -> Result<(String, String), String> {
    resolve_ews_endpoint_and_user(store, account)
}

pub(crate) fn resolve_ews_endpoint_and_user(
    store: &MailboxStore,
    account: &Account,
) -> Result<(String, String), String> {
    let config = store
        .account_server_config(account.id)
        .map_err(|error| error.to_string())?;
    if let Some(cfg) = config {
        let host = cfg.incoming.host.trim();
        if !host.is_empty() {
            let endpoint = ews_endpoint_from_incoming(&cfg.incoming)?;
            let username = cfg
                .incoming_username
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| account.email.clone());
            return Ok((endpoint, username));
        }
    }
    Err(
        "无法解析 Exchange EWS 端点。请在设置中重新授权密码，或配置账户服务器主机（如 mail.company.com）。"
            .to_owned(),
    )
}

pub(crate) fn ews_endpoint_from_incoming(
    incoming: &mailbox_core::MailServerPreset,
) -> Result<String, String> {
    let host = incoming.host.trim();
    if host.is_empty() {
        return Err("请填写 Exchange EWS 主机。".to_owned());
    }
    let port = if incoming.port == 0 {
        443
    } else {
        incoming.port
    };
    Ok(
        if host.starts_with("http://") || host.starts_with("https://") {
            if host.contains("/EWS/") {
                host.to_owned()
            } else {
                format!("{}/EWS/Exchange.asmx", host.trim_end_matches('/'))
            }
        } else {
            format!("https://{host}:{port}/EWS/Exchange.asmx")
        },
    )
}

/// 探测成功后，把实际使用的 EWS 端点写入 `server_config`（若尚无）。
pub(crate) fn ensure_exchange_server_config(
    store: &MailboxStore,
    account: &Account,
    endpoint: &str,
    username: &str,
) -> Result<(), String> {
    if store
        .account_server_config(account.id)
        .map_err(|e| e.to_string())?
        .is_some()
    {
        return Ok(());
    }
    let Some((host, port)) = ews_host_port_from_endpoint(endpoint) else {
        return Ok(());
    };
    let domain = account
        .email
        .split_once('@')
        .map(|(_, d)| d.to_owned())
        .unwrap_or_default();
    let config = AccountServerConfig {
        account_id: account.id,
        source: "exchange_probe".to_owned(),
        domain,
        incoming: mailbox_core::MailServerPreset {
            host: host.clone(),
            port,
            security: mailbox_core::SocketSecurity::Ssl,
        },
        outgoing: mailbox_core::MailServerPreset {
            host,
            port,
            security: mailbox_core::SocketSecurity::Ssl,
        },
        auth_hint: "app_password".to_owned(),
        incoming_username: Some(username.to_owned()),
        outgoing_username: Some(username.to_owned()),
    };
    store
        .upsert_account_server_config(&config)
        .map_err(|error| error.to_string())
}

pub(crate) fn ews_host_port_from_endpoint(endpoint: &str) -> Option<(String, u16)> {
    let rest = endpoint
        .trim()
        .strip_prefix("https://")
        .or_else(|| endpoint.trim().strip_prefix("http://"))?;
    let hostport = rest.split('/').next().filter(|value| !value.is_empty())?;
    if let Some((host, port)) = hostport.rsplit_once(':') {
        if host.is_empty() {
            return None;
        }
        let port = port.parse().ok()?;
        Some((host.to_owned(), port))
    } else {
        Some((hostport.to_owned(), 443))
    }
}
