//! 内置邮箱服务商配置库。

use crate::{AppError, AppResult, ProtocolKind};
use serde::{Deserialize, Serialize};

const BUILTIN_PROVIDER_JSON: &str = include_str!("../providers/mail_providers.json");

/// 连接加密方式。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SocketSecurity {
    /// 隐式 TLS/SSL。
    Ssl,
    /// 明文连接后 STARTTLS。
    Starttls,
}

/// IMAP 登录凭据类型。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ImapAuthKind {
    /// 密码或授权码（LOGIN）。
    #[default]
    Password,
    /// `OAuth2` access token（AUTHENTICATE XOAUTH2）。
    OAuthAccessToken,
}

/// 单个收信或发信服务器配置。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MailServerPreset {
    /// 主机名。
    pub host: String,
    /// 端口。
    pub port: u16,
    /// 加密方式。
    pub security: SocketSecurity,
}

/// 服务商配置。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MailProviderPreset {
    /// 精确匹配的邮箱域名。
    pub domain: String,
    /// 协议类型。
    pub protocol: ProtocolKind,
    /// 收信服务器。
    pub incoming: MailServerPreset,
    /// 发信服务器。
    pub outgoing: MailServerPreset,
    /// 鉴权提示，如 `app_password` / `oauth2`。
    pub auth_hint: String,
    /// UI 中展示的密钥输入标签。
    #[serde(default)]
    pub auth_secret_label: Option<String>,
    /// 获取授权码或完成授权的帮助入口。
    #[serde(default)]
    pub auth_help_url: Option<String>,
}

/// 账户级服务器覆盖项。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MailServerOverrides {
    /// 收信主机覆盖。
    pub incoming_host: Option<String>,
    /// 收信端口覆盖。
    pub incoming_port: Option<u16>,
    /// 收信加密方式覆盖。
    pub incoming_security: Option<SocketSecurity>,
    /// 发信主机覆盖。
    pub outgoing_host: Option<String>,
    /// 发信端口覆盖。
    pub outgoing_port: Option<u16>,
    /// 发信加密方式覆盖。
    pub outgoing_security: Option<SocketSecurity>,
}

impl MailServerOverrides {
    /// 是否已经提供完整手动收发服务器配置。
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.incoming_host.is_some()
            && self.incoming_port.is_some()
            && self.incoming_security.is_some()
            && self.outgoing_host.is_some()
            && self.outgoing_port.is_some()
            && self.outgoing_security.is_some()
    }

    /// 将非空覆盖项应用到已解析配置。
    pub fn apply_to_config(&self, config: &mut ResolvedMailProviderConfig) {
        if let Some(host) = &self.incoming_host {
            config.incoming.host.clone_from(host);
        }
        if let Some(port) = self.incoming_port {
            config.incoming.port = port;
        }
        if let Some(security) = self.incoming_security {
            config.incoming.security = security;
        }
        if let Some(host) = &self.outgoing_host {
            config.outgoing.host.clone_from(host);
        }
        if let Some(port) = self.outgoing_port {
            config.outgoing.port = port;
        }
        if let Some(security) = self.outgoing_security {
            config.outgoing.security = security;
        }
    }
}

/// 由内置服务商与账户覆盖项合成的一键配置结果。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ResolvedMailProviderConfig {
    /// 匹配域名。
    pub domain: String,
    /// 协议类型。
    pub protocol: ProtocolKind,
    /// 收信服务器。
    pub incoming: MailServerPreset,
    /// 发信服务器。
    pub outgoing: MailServerPreset,
    /// 鉴权提示，如 `app_password` / `oauth2`。
    pub auth_hint: String,
    /// UI 中展示的密钥输入标签。
    pub auth_secret_label: Option<String>,
    /// 获取授权码或完成授权的帮助入口。
    pub auth_help_url: Option<String>,
    /// 是否使用了内置服务商配置。
    pub used_builtin_preset: bool,
}

/// 内置服务商配置库。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderCatalog {
    presets: Vec<MailProviderPreset>,
}

impl ProviderCatalog {
    /// 从 JSON 文本加载配置库。
    ///
    /// # Errors
    ///
    /// 当 JSON 格式无效或域名重复时返回校验错误。
    pub fn from_json(text: &str) -> AppResult<Self> {
        let presets: Vec<MailProviderPreset> =
            serde_json::from_str(text).map_err(|error| AppError::Validation {
                code: "PROVIDER_PRESET_JSON_INVALID".to_owned(),
                message: error.to_string(),
            })?;
        validate_unique_domains(&presets)?;
        Ok(Self { presets })
    }

    /// 加载内置配置库。
    ///
    /// # Errors
    ///
    /// 当内置 JSON 无法解析时返回错误。
    pub fn built_in() -> AppResult<Self> {
        Self::from_json(BUILTIN_PROVIDER_JSON)
    }

    /// 按邮箱地址或域名精确查找配置。
    #[must_use]
    pub fn find(&self, email_or_domain: &str) -> Option<&MailProviderPreset> {
        let domain = normalize_domain(email_or_domain);
        self.presets.iter().find(|preset| preset.domain == domain)
    }

    /// 解析账户的一键配置。账户覆盖项优先，缺失字段由内置服务商补齐。
    ///
    /// # Errors
    ///
    /// 当域名未知且覆盖项不足以构成完整 IMAP/SMTP 配置时返回校验错误。
    pub fn resolve_imap_smtp(
        &self,
        email: &str,
        overrides: &MailServerOverrides,
    ) -> AppResult<ResolvedMailProviderConfig> {
        let domain = normalize_domain(email);
        let preset = self.find(&domain);
        let incoming = resolve_server(
            preset.map(|value| &value.incoming),
            overrides.incoming_host.clone(),
            overrides.incoming_port,
            overrides.incoming_security,
            "incoming",
            &domain,
        )?;
        let outgoing = resolve_server(
            preset.map(|value| &value.outgoing),
            overrides.outgoing_host.clone(),
            overrides.outgoing_port,
            overrides.outgoing_security,
            "outgoing",
            &domain,
        )?;
        Ok(ResolvedMailProviderConfig {
            domain,
            protocol: preset.map_or(ProtocolKind::ImapSmtp, |value| value.protocol),
            incoming,
            outgoing,
            auth_hint: preset.map_or_else(|| "manual".to_owned(), |value| value.auth_hint.clone()),
            auth_secret_label: preset.and_then(|value| value.auth_secret_label.clone()),
            auth_help_url: preset.and_then(|value| value.auth_help_url.clone()),
            used_builtin_preset: preset.is_some(),
        })
    }

    /// 返回全部配置。
    #[must_use]
    pub fn presets(&self) -> &[MailProviderPreset] {
        &self.presets
    }
}

fn resolve_server(
    preset: Option<&MailServerPreset>,
    host: Option<String>,
    port: Option<u16>,
    security: Option<SocketSecurity>,
    label: &str,
    domain: &str,
) -> AppResult<MailServerPreset> {
    let host = host
        .or_else(|| preset.map(|value| value.host.clone()))
        .ok_or_else(|| missing_server_field(label, "host", domain))?;
    let port = port
        .or_else(|| preset.map(|value| value.port))
        .ok_or_else(|| missing_server_field(label, "port", domain))?;
    let security = security
        .or_else(|| preset.map(|value| value.security))
        .ok_or_else(|| missing_server_field(label, "security", domain))?;
    Ok(MailServerPreset {
        host,
        port,
        security,
    })
}

fn missing_server_field(label: &str, field: &str, domain: &str) -> AppError {
    AppError::Validation {
        code: "PROVIDER_CONFIG_INCOMPLETE".to_owned(),
        message: format!("{label} {field} is required for unknown provider domain: {domain}"),
    }
}

fn normalize_domain(email_or_domain: &str) -> String {
    email_or_domain
        .rsplit_once('@')
        .map_or(email_or_domain, |(_, domain)| domain)
        .trim()
        .to_ascii_lowercase()
}

fn validate_unique_domains(presets: &[MailProviderPreset]) -> AppResult<()> {
    let mut domains = std::collections::HashSet::new();
    for preset in presets {
        if !domains.insert(preset.domain.as_str()) {
            return Err(AppError::Validation {
                code: "PROVIDER_PRESET_DUPLICATE_DOMAIN".to_owned(),
                message: format!("duplicate provider domain: {}", preset.domain),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_catalog_resolves_qq_without_network_probe() {
        let catalog = ProviderCatalog::built_in().expect("builtin provider JSON is valid");
        let preset = catalog.find("user@qq.com").expect("qq provider exists");

        assert_eq!(preset.incoming.host, "imap.qq.com");
        assert_eq!(preset.incoming.port, 993);
        assert_eq!(preset.outgoing.host, "smtp.qq.com");
        assert_eq!(preset.outgoing.security, SocketSecurity::Ssl);
        assert_eq!(preset.auth_secret_label.as_deref(), Some("授权码"));
        assert_eq!(
            preset.auth_help_url.as_deref(),
            Some("https://mail.qq.com/")
        );
    }

    #[test]
    fn built_in_catalog_uses_verified_sjtu_ports() {
        let catalog = ProviderCatalog::built_in().expect("builtin provider JSON is valid");
        let preset = catalog
            .find("fixture-user@alumni.sjtu.edu.cn")
            .expect("sjtu provider exists");

        assert_eq!(preset.incoming.host, "mail.alumni.sjtu.edu.cn");
        assert_eq!(preset.incoming.port, 993);
        assert_eq!(preset.outgoing.port, 465);
    }

    #[test]
    fn built_in_catalog_covers_domestic_app_password_providers() {
        let catalog = ProviderCatalog::built_in().expect("builtin provider JSON is valid");

        for domain in ["qq.com", "163.com", "126.com", "yeah.net", "139.com"] {
            let preset = catalog.find(domain).expect("domestic provider exists");
            assert_eq!(preset.auth_hint, "app_password", "{domain}");
            assert!(preset.auth_secret_label.is_some(), "{domain}");
        }
    }

    #[test]
    fn unknown_domain_returns_none() {
        let catalog = ProviderCatalog::built_in().expect("builtin provider JSON is valid");

        assert!(catalog.find("unknown.example").is_none());
    }

    #[test]
    fn resolve_uses_builtin_preset_without_network_probe() {
        let catalog = ProviderCatalog::built_in().expect("builtin provider JSON is valid");
        let resolved = catalog
            .resolve_imap_smtp("user@qq.com", &MailServerOverrides::default())
            .expect("qq resolves");

        assert!(resolved.used_builtin_preset);
        assert_eq!(resolved.incoming.host, "imap.qq.com");
        assert_eq!(resolved.outgoing.port, 465);
        assert_eq!(resolved.auth_secret_label.as_deref(), Some("授权码"));
    }

    #[test]
    fn account_overrides_take_precedence_over_builtin_preset() {
        let catalog = ProviderCatalog::built_in().expect("builtin provider JSON is valid");
        let resolved = catalog
            .resolve_imap_smtp(
                "fixture-user@alumni.sjtu.edu.cn",
                &MailServerOverrides {
                    incoming_port: Some(993),
                    outgoing_port: Some(587),
                    outgoing_security: Some(SocketSecurity::Starttls),
                    ..MailServerOverrides::default()
                },
            )
            .expect("sjtu resolves with overrides");

        assert_eq!(resolved.incoming.host, "mail.alumni.sjtu.edu.cn");
        assert_eq!(resolved.outgoing.port, 587);
        assert_eq!(resolved.outgoing.security, SocketSecurity::Starttls);
    }

    #[test]
    fn unknown_domain_requires_complete_manual_config() {
        let catalog = ProviderCatalog::built_in().expect("builtin provider JSON is valid");
        let error = catalog
            .resolve_imap_smtp(
                "user@example.invalid",
                &MailServerOverrides {
                    incoming_host: Some("imap.example.invalid".to_owned()),
                    incoming_port: Some(993),
                    incoming_security: Some(SocketSecurity::Ssl),
                    ..MailServerOverrides::default()
                },
            )
            .expect_err("outgoing config is missing");

        assert!(matches!(
            error,
            AppError::Validation { code, .. } if code == "PROVIDER_CONFIG_INCOMPLETE"
        ));
    }
}
