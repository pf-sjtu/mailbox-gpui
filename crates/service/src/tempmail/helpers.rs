use super::*;

pub(crate) fn temp_mail_network_client(
    base: String,
) -> Result<mailbox_backends::tempmail::TempMailClient, String> {
    crate::network_policy::require_network_access_str()?;
    mailbox_backends::tempmail::TempMailClient::with_base_url(base)
        .map_err(|error| error.to_string())
}

/// 临时邮箱服务级 admin 口令的 app-level keyring target（nil UUID）。
pub(crate) fn tempmail_admin_target() -> CredentialTarget {
    CredentialTarget::new(Uuid::nil(), CredentialKind::TempEmailAdminPassword)
}

pub(crate) fn tempmail_admin_password() -> Result<Option<String>, String> {
    Ok(AppSecretStore
        .get_secret(&tempmail_admin_target())
        .map_err(|error| error.to_string())?
        .map(|secret| secret.trim().to_owned())
        .filter(|secret| !secret.is_empty()))
}

/// 解析 worker 基址：优先用传入值，否则取持久化配置的 worker 域名，补 `https://`。
pub(crate) fn resolve_tempmail_worker_base_url(provided: Option<String>) -> Result<String, String> {
    if let Some(url) = provided
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
    {
        return Ok(normalize_worker_base_url(&url));
    }
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    let domain = config
        .temp_mail
        .worker_domain
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| {
            "temp mail worker not configured; call tempmail_config_set or pass worker_base_url"
                .to_owned()
        })?;
    Ok(normalize_worker_base_url(&domain))
}

/// 域名补全为 `https://` 完整 URL（已带 scheme 则原样）。
pub(crate) fn normalize_worker_base_url(value: &str) -> String {
    let value = value.trim().trim_end_matches('/');
    if value.starts_with("http://") || value.starts_with("https://") {
        value.to_owned()
    } else {
        format!("https://{value}")
    }
}

pub(crate) fn temp_mail_jwt(temp_address_id: Uuid) -> Result<String, String> {
    AppSecretStore
        .get_secret(&CredentialTarget::new(
            temp_address_id,
            CredentialKind::TempEmailJwt,
        ))
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "temp mail jwt not found for address".to_owned())
}

pub(crate) fn store_temp_mail_jwt(id: Uuid, jwt: &str) -> Result<(), String> {
    AppSecretStore
        .set_secret(
            &CredentialTarget::new(id, CredentialKind::TempEmailJwt),
            jwt,
        )
        .map_err(|error| error.to_string())
}

/// 解析地址 JWT：本 id → 同邮箱 `TempEmail` 账户 id → admin `show_password`。
/// 成功后把 JWT 写回请求 id 与同邮箱账户 id，消除双 id 错位。
pub(crate) async fn temp_mail_jwt_or_admin(
    temp_address_id: Uuid,
    client: &mailbox_backends::tempmail::TempMailClient,
) -> Result<String, String> {
    if let Ok(jwt) = temp_mail_jwt(temp_address_id) {
        return Ok(jwt);
    }

    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let local = store
        .list_temp_addresses()
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|address| address.id == temp_address_id);
    let address_email = local.as_ref().map(|item| item.address.clone());

    // 同邮箱已 pin 的 TempEmail 账户可能持有 JWT（id 不一致时）。
    if let Some(email) = address_email.as_deref() {
        for account in store
            .list_accounts()
            .map_err(|error| error.to_string())?
            .into_iter()
            .filter(|account| {
                account.protocol == ProtocolKind::TempEmail
                    && account.email.eq_ignore_ascii_case(email)
            })
        {
            if let Ok(jwt) = temp_mail_jwt(account.id) {
                store_temp_mail_jwt(temp_address_id, &jwt)?;
                return Ok(jwt);
            }
        }
    }

    temp_mail_jwt_force_admin(temp_address_id, client).await
}

/// 强制经 admin `show_password` 换取新 JWT（忽略 keyring 旧值）。
/// 用于 keyring 中 JWT 过期/被吊销后的恢复。
pub(crate) async fn temp_mail_jwt_force_admin(
    temp_address_id: Uuid,
    client: &mailbox_backends::tempmail::TempMailClient,
) -> Result<String, String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let local = store
        .list_temp_addresses()
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|address| address.id == temp_address_id);
    let address_email = local.as_ref().map(|item| item.address.clone());
    let remote_id = local.and_then(|item| item.remote_id).ok_or_else(|| {
        "temp mail jwt refresh failed: remote address id unknown; open address list once with admin password configured"
            .to_owned()
    })?;
    let admin_password = tempmail_admin_password()?
        .ok_or_else(|| "temp mail admin password not configured".to_owned())?;
    let jwt = client
        .admin_show_password(remote_id, &admin_password)
        .await
        .map_err(|error| error.to_string())?;
    store_temp_mail_jwt(temp_address_id, &jwt)?;
    if let Some(email) = address_email.as_deref() {
        for account in store
            .list_accounts()
            .map_err(|error| error.to_string())?
            .into_iter()
            .filter(|account| {
                account.protocol == ProtocolKind::TempEmail
                    && account.email.eq_ignore_ascii_case(email)
                    && account.id != temp_address_id
            })
        {
            let _ = store_temp_mail_jwt(account.id, &jwt);
        }
    }
    Ok(jwt)
}

pub(crate) fn temp_mail_error_allows_admin_fallback(error_text: &str) -> bool {
    let lower = error_text.to_ascii_lowercase();
    if lower.contains("tempmail_http_failed")
        || lower.contains("timeout")
        || lower.contains("timed out")
        || lower.contains("connection")
    {
        return false;
    }
    lower.contains("no balance")
        || lower.contains("余额")
        || lower.contains("no_balance")
        || lower.contains("tempmail_send_rejected")
        || lower.contains("denied")
}

pub(crate) fn reject_temp_mail_send_if_read_only(
    temp_address_id: Uuid,
    from_mail: &str,
    to_mail: &str,
) -> Result<(), String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let Some(account) = store
        .list_accounts()
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|account| {
            account.id == temp_address_id || account.email.eq_ignore_ascii_case(from_mail)
        })
    else {
        return Ok(());
    };
    let draft = OutboundMessage {
        from: EmailAddress {
            display_name: None,
            address: from_mail.to_owned(),
        },
        to: vec![EmailAddress {
            display_name: None,
            address: to_mail.to_owned(),
        }],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: String::new(),
        text_body: String::new(),
        html_body: None,
        attachments: Vec::new(),
        request_read_receipt: false,
        extra_headers: Vec::new(),
    };
    compose_policy_allows_recipients(&account, &config, &draft)
}

pub(crate) fn strip_app_error_prefix(text: &str) -> String {
    text.trim()
        .trim_start_matches(|c: char| !c.is_ascii_alphanumeric() && c != '[')
        .replace("network error TEMPMAIL_HTTP_STATUS_FAILED: ", "")
        .replace("network error TEMPMAIL_HTTP_FAILED: ", "")
        .replace("auth error TEMPMAIL_AUTH_FAILED: ", "")
        .replace("validation error TEMPMAIL_JWT_EMPTY: ", "")
        .replace("temp mail endpoint returned HTTP 400: ", "")
        .replace("temp mail endpoint returned HTTP 401: ", "")
        .replace("temp mail endpoint returned HTTP 403: ", "")
        .replace("temp mail endpoint returned HTTP 500: ", "")
        .trim()
        .to_owned()
}
