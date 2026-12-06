// account/parse 子领域的 helper 函数，从 account.rs 拆出。
#![allow(clippy::too_many_lines, clippy::too_many_arguments)]
#[allow(clippy::wildcard_imports)]
use crate::*;

pub(crate) fn parse_auth_type(value: Option<&str>) -> Result<AuthType, String> {
    match value
        .unwrap_or("app_password")
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "password" => Ok(AuthType::Password),
        "oauth2" => Ok(AuthType::OAuth2),
        "app_password" => Ok(AuthType::AppPassword),
        other => Err(format!("unsupported auth type: {other}")),
    }
}

pub(crate) fn auth_type_as_str(value: AuthType) -> &'static str {
    match value {
        AuthType::Password => "password",
        AuthType::OAuth2 => "oauth2",
        AuthType::AppPassword => "app_password",
    }
}

pub(crate) fn parse_account_status(value: &str) -> Result<AccountStatus, String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "active" => Ok(AccountStatus::Active),
        "disabled" => Ok(AccountStatus::Disabled),
        "needs_auth" => Ok(AccountStatus::NeedsAuth),
        "error" => Ok(AccountStatus::Error),
        "pending_cleanup" => Ok(AccountStatus::PendingCleanup),
        other => Err(format!("unsupported account status: {other}")),
    }
}

pub(crate) fn parse_proxy_kind(value: &str) -> Result<ProxyKind, String> {
    ProxyKind::parse(value).ok_or_else(|| format!("unsupported proxy kind: {value}"))
}

pub(crate) fn validate_proxy_config(config: &AccountProxyConfig) -> Result<(), String> {
    if config.host.trim().is_empty() {
        return Err("proxy host must not be empty".to_owned());
    }
    if config.port == 0 {
        return Err("proxy port must not be 0".to_owned());
    }
    Ok(())
}

pub(crate) fn account_status_as_str(value: AccountStatus) -> &'static str {
    match value {
        AccountStatus::Active => "active",
        AccountStatus::Disabled => "disabled",
        AccountStatus::NeedsAuth => "needs_auth",
        AccountStatus::Error => "error",
        AccountStatus::PendingCleanup => "pending_cleanup",
    }
}
