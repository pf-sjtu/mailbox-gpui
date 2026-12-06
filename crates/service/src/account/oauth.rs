// account/oauth 子领域的 helper 函数，从 account.rs 拆出。
#![allow(clippy::too_many_lines, clippy::too_many_arguments)]
#[allow(clippy::wildcard_imports)]
use crate::*;

pub(crate) fn parse_oauth_provider(value: &str) -> Result<OAuthProvider, String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "google" | "gmail" => Ok(OAuthProvider::Google),
        "microsoft" | "outlook" | "office365" | "m365" => Ok(OAuthProvider::Microsoft),
        other => Err(format!("unsupported OAuth provider: {other}")),
    }
}

/// 从解析结果判定 OAuth 提供方。
///
/// 微软系判据覆盖：POX Autodiscover 来源（M365 自定义域，微软已停用 basic auth，
/// 密码表单必败）、office365/outlook 系主机名、内置 oauth2 预设域名。
/// Google 系判据覆盖 gmail/googlemail 域名与主机。
pub(crate) fn oauth_provider_for_resolution(
    source: ConfigResolutionSource,
    config: &mailbox_core::ResolvedMailProviderConfig,
) -> Option<&'static str> {
    if matches!(source, ConfigResolutionSource::MicrosoftAutodiscover) {
        return Some("microsoft");
    }
    let haystacks = [
        config.domain.as_str(),
        config.incoming.host.as_str(),
        config.outgoing.host.as_str(),
    ];
    let hits = |needle: &str| {
        haystacks
            .iter()
            .any(|value| value.to_ascii_lowercase().contains(needle))
    };
    if hits("office365.com")
        || hits("outlook.com")
        || hits("live.com")
        || hits("hotmail")
        || hits("msn.com")
    {
        return Some("microsoft");
    }
    if hits("gmail.com") || hits("googlemail.com") || hits("google.com") {
        return Some("google");
    }
    let hint = config.auth_hint.to_ascii_lowercase();
    if hint.contains("oauth") {
        // 只知是 OAuth 但 provider 不明：按域名兜底一次，仍不明则交给前端提示。
        if hits("microsoft") {
            return Some("microsoft");
        }
    }
    None
}

pub(crate) fn oauth_provider_as_str(provider: OAuthProvider) -> &'static str {
    match provider {
        OAuthProvider::Google => "google",
        OAuthProvider::Microsoft => "microsoft",
    }
}

pub(crate) fn resolve_oauth_client_id(
    provider: OAuthProvider,
    override_value: Option<&str>,
) -> Result<String, String> {
    if let Some(value) = override_value.filter(|value| !value.trim().is_empty()) {
        return Ok(value.trim().to_owned());
    }
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    match provider {
        OAuthProvider::Google => {
            if let Some(value) = config
                .oauth
                .google_client_id
                .filter(|s| !s.trim().is_empty())
            {
                return Ok(value.trim().to_owned());
            }
            // 强制兼容：无自建 Google Cloud 应用时回退 Thunderbird 公共客户端（同意页显示为 Mozilla Thunderbird Email）。
            Ok(mailbox_core::THUNDERBIRD_GOOGLE_OAUTH_CLIENT_ID.to_owned())
        }
        OAuthProvider::Microsoft => {
            if let Some(value) = config
                .oauth
                .microsoft_client_id
                .filter(|s| !s.trim().is_empty())
            {
                return Ok(value.trim().to_owned());
            }
            // 强制兼容：无自建 Azure 应用时回退 Thunderbird 公共客户端（同意页显示为 Thunderbird）。
            Ok(mailbox_core::THUNDERBIRD_MICROSOFT_OAUTH_CLIENT_ID.to_owned())
        }
    }
}
