//! 一键添加账户的配置解析引擎。

use crate::{
    AppError, AppResult, MailServerOverrides, ProviderCatalog, ResolvedMailProviderConfig,
    fetch_microsoft_autodiscover, fetch_mozilla_autoconfig, fetch_srv_records,
    resolve_from_srv_records,
};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// 配置解析来源。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConfigResolutionSource {
    /// 用户提供了完整手动服务器配置。
    ManualOverride,
    /// 命中内置 provider catalog。
    BuiltinProvider,
    /// 命中 Mozilla autoconfig HTTP 配置。
    MozillaAutoconfig,
    /// 命中 DNS SRV 记录。
    DnsSrv,
    /// 命中 Microsoft POX Autodiscover。
    MicrosoftAutodiscover,
}

/// 一键配置解析结果。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccountConfigResolution {
    /// 统一后的 IMAP/SMTP 或 POP3/SMTP 配置。
    pub config: ResolvedMailProviderConfig,
    /// 配置来源。
    pub source: ConfigResolutionSource,
}

/// 一键添加账户配置引擎。
#[derive(Debug, Clone)]
pub struct AccountConfigEngine {
    catalog: ProviderCatalog,
    timeout: Duration,
}

impl AccountConfigEngine {
    /// 创建配置引擎。
    #[must_use]
    pub const fn new(catalog: ProviderCatalog, timeout: Duration) -> Self {
        Self { catalog, timeout }
    }

    /// 使用内置 provider catalog 创建配置引擎。
    ///
    /// # Errors
    ///
    /// 当内置 provider JSON 无法解析时返回错误。
    pub fn built_in(timeout: Duration) -> AppResult<Self> {
        Ok(Self::new(ProviderCatalog::built_in()?, timeout))
    }

    /// 按固定优先级解析账号配置。
    ///
    /// # Errors
    ///
    /// 当所有配置来源都失败，且手动覆盖不完整时返回校验错误。
    pub async fn resolve(
        &self,
        email: &str,
        overrides: &MailServerOverrides,
    ) -> AppResult<AccountConfigResolution> {
        if overrides.is_complete() {
            return Ok(AccountConfigResolution {
                config: self.catalog.resolve_imap_smtp(email, overrides)?,
                source: ConfigResolutionSource::ManualOverride,
            });
        }

        if self.catalog.find(email).is_some() {
            return Ok(AccountConfigResolution {
                config: self.catalog.resolve_imap_smtp(email, overrides)?,
                source: ConfigResolutionSource::BuiltinProvider,
            });
        }

        if let Ok(mut config) = fetch_mozilla_autoconfig(email, self.timeout).await {
            overrides.apply_to_config(&mut config);
            return Ok(AccountConfigResolution {
                config,
                source: ConfigResolutionSource::MozillaAutoconfig,
            });
        }

        if let Ok(records) = fetch_srv_records(email, self.timeout).await
            && let Ok(mut config) = resolve_from_srv_records(email, &records)
        {
            overrides.apply_to_config(&mut config);
            return Ok(AccountConfigResolution {
                config,
                source: ConfigResolutionSource::DnsSrv,
            });
        }

        if let Ok(mut config) = fetch_microsoft_autodiscover(email, self.timeout).await {
            overrides.apply_to_config(&mut config);
            return Ok(AccountConfigResolution {
                config,
                source: ConfigResolutionSource::MicrosoftAutodiscover,
            });
        }

        Err(AppError::validation(
            "ACCOUNT_CONFIG_DISCOVERY_FAILED",
            "no complete manual, built-in, autoconfig, SRV, or Microsoft Autodiscover configuration found",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SocketSecurity;

    #[tokio::test]
    async fn resolves_known_provider_without_network() {
        let engine =
            AccountConfigEngine::built_in(Duration::from_millis(1)).expect("builtin catalog loads");

        let resolved = engine
            .resolve("user@qq.com", &MailServerOverrides::default())
            .await
            .expect("known provider resolves");

        assert_eq!(resolved.source, ConfigResolutionSource::BuiltinProvider);
        assert_eq!(resolved.config.incoming.host, "imap.qq.com");
    }

    #[tokio::test]
    async fn complete_manual_config_wins_for_unknown_domain() {
        let engine =
            AccountConfigEngine::built_in(Duration::from_millis(1)).expect("builtin catalog loads");

        let resolved = engine
            .resolve(
                "user@example.invalid",
                &MailServerOverrides {
                    incoming_host: Some("imap.example.invalid".to_owned()),
                    incoming_port: Some(993),
                    incoming_security: Some(SocketSecurity::Ssl),
                    outgoing_host: Some("smtp.example.invalid".to_owned()),
                    outgoing_port: Some(465),
                    outgoing_security: Some(SocketSecurity::Ssl),
                },
            )
            .await
            .expect("manual config resolves");

        assert_eq!(resolved.source, ConfigResolutionSource::ManualOverride);
        assert_eq!(resolved.config.incoming.host, "imap.example.invalid");
        assert!(!resolved.config.used_builtin_preset);
    }
}
