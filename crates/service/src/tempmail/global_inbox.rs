//! 全局管理收件箱：手动只读，内容仅在请求内存中，不接账户、存档或通知。
use super::*;
use crate::dtos::AppCommandErrorDto;
use mailbox_core::{AppError, AppResult};
use serde::{Deserialize, Serialize};

const PAGE_SIZE: u32 = 10;
const BODY_LIMIT: usize = 8 * 1024 * 1024;
/// 全局临时邮箱接口结果。
pub type CommandResult<T> = Result<T, AppCommandErrorDto>;

/// 全局收件箱分页请求参数。
#[derive(Deserialize)]
pub struct GlobalInboxPageRequest {
    /// 偏移量。
    pub offset: u32,
}
/// 全局收件箱详情请求参数。
#[derive(Deserialize)]
pub struct GlobalInboxDetailRequest {
    /// 标识。
    pub id: i64,
    /// 偏移量。
    pub offset: u32,
}
/// 全局收件箱项目。
#[derive(Serialize)]
pub struct GlobalInboxItem {
    /// 标识。
    pub id: i64,
    /// 来源。
    pub source: String,
    /// 地址。
    pub address: String,
    /// 主题。
    pub subject: String,
    /// 创建。
    pub created_at: String,
}
/// 全局收件箱分页。
#[derive(Serialize)]
pub struct GlobalInboxPage {
    /// 项目。
    pub items: Vec<GlobalInboxItem>,
    /// 下一偏移量。
    pub next_offset: Option<u32>,
}

fn stopped() -> AppError {
    AppError::validation(
        "TEMPMAIL_GLOBAL_DISABLED",
        "全局管理收件箱尚未启用或配置已变化",
    )
}

fn configured_client(config: &AppConfig) -> AppResult<mailbox_backends::tempmail::TempMailClient> {
    crate::network_policy::require_network_access()?;
    let worker = config
        .temp_mail
        .worker_domain
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(stopped)?;
    mailbox_backends::tempmail::TempMailClient::with_global_admin_base_url(
        &normalize_worker_base_url(worker),
    )
}

fn context() -> AppResult<(
    mailbox_backends::tempmail::TempMailClient,
    String,
    Option<String>,
)> {
    crate::require_app_unlocked()
        .map_err(|_| AppError::validation("APP_LOCKED", "请先解锁应用"))?;
    let config = AppConfig::load_default()?;
    if !config.temp_mail.global_inbox_enabled {
        return Err(stopped());
    }
    let client = configured_client(&config)?;
    let admin = tempmail_admin_password()
        .map_err(|_| stopped())?
        .ok_or_else(|| {
            AppError::validation("TEMPMAIL_ADMIN_PASSWORD_EMPTY", "请先配置管理员口令")
        })?;
    Ok((client, admin, config.temp_mail.worker_domain))
}

fn finish_context(worker: Option<&str>) -> AppResult<()> {
    crate::require_app_unlocked()
        .map_err(|_| AppError::validation("APP_LOCKED", "请先解锁应用"))?;
    let config = AppConfig::load_default()?;
    if !config.temp_mail.global_inbox_enabled || config.temp_mail.worker_domain.as_deref() != worker
    {
        return Err(stopped());
    }
    Ok(())
}

/// 处理全局收件箱设置启用。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回结构化业务错误。
pub fn temp_mail_global_inbox_set_enabled(enabled: bool) -> CommandResult<TempMailConfigStatusDto> {
    let action = || -> AppResult<_> {
        crate::require_app_unlocked()
            .map_err(|_| AppError::validation("APP_LOCKED", "请先解锁应用"))?;
        let paths = AppPaths::default_paths()?;
        let validated = AppConfig::load_from_paths(&paths)?;
        if enabled {
            configured_client(&validated)?;
            if tempmail_admin_password().map_err(|_| stopped())?.is_none() {
                return Err(AppError::validation(
                    "TEMPMAIL_ADMIN_PASSWORD_EMPTY",
                    "请先配置管理员口令",
                ));
            }
        }
        let mut changed = false;
        AppConfig::update_at_paths(&paths, |config| {
            if enabled && config.temp_mail.worker_domain != validated.temp_mail.worker_domain {
                changed = true;
            } else {
                config.temp_mail.global_inbox_enabled = enabled;
            }
        })?;
        if changed {
            return Err(stopped());
        }
        super::tempmail_config_status().map_err(|_| stopped())
    };
    action().map_err(AppCommandErrorDto::from_app_error)
}

/// 处理全局收件箱分页。
///
/// # Errors
///
/// 验证请求或执行对应的本地及远端操作失败时返回结构化业务错误。
pub async fn temp_mail_global_inbox_page(
    request: GlobalInboxPageRequest,
) -> CommandResult<GlobalInboxPage> {
    async {
        let (client, admin, worker) = context()?;
        let page = client
            .admin_global_mails(&admin, PAGE_SIZE, request.offset)
            .await?;
        finish_context(worker.as_deref())?;
        let next_offset = (page.results.len() == PAGE_SIZE as usize)
            .then(|| request.offset.checked_add(PAGE_SIZE))
            .flatten();
        Ok(GlobalInboxPage {
            items: page
                .results
                .into_iter()
                .map(|mail| GlobalInboxItem {
                    id: mail.id,
                    source: fix_utf8_mojibake(&mail.source),
                    address: mail.address,
                    subject: fix_utf8_mojibake(&mail.subject),
                    created_at: mail.created_at,
                })
                .collect(),
            next_offset,
        })
    }
    .await
    .map_err(AppCommandErrorDto::from_app_error)
}

/// 处理全局收件箱详情。
///
/// # Errors
///
/// 验证请求或执行对应的本地及远端操作失败时返回结构化业务错误。
pub async fn temp_mail_global_inbox_detail(
    request: GlobalInboxDetailRequest,
) -> CommandResult<TempMailMessageDetailDto> {
    async {
        let (client, admin, worker) = context()?;
        let mail = client
            .admin_global_mail_detail(&admin, request.id, PAGE_SIZE, request.offset)
            .await?;
        finish_context(worker.as_deref())?;
        let detail = detail_dto(mail)?;
        finish_context(worker.as_deref())?;
        Ok(detail)
    }
    .await
    .map_err(AppCommandErrorDto::from_app_error)
}

fn detail_dto(
    mail: mailbox_backends::tempmail::TempMailMessage,
) -> AppResult<TempMailMessageDetailDto> {
    let (text, html) = parse_temp_mail_body(&mail.raw);
    if text
        .len()
        .saturating_add(html.as_ref().map_or(0, String::len))
        > BODY_LIMIT
    {
        return Err(AppError::validation(
            "TEMPMAIL_GLOBAL_READ_LIMIT",
            "邮件正文超过安全展示上限",
        ));
    }
    let codes = temp_mail_detail_codes(&mail.subject, &text, mail.server_codes);
    Ok(TempMailMessageDetailDto {
        id: mail.id,
        source: fix_utf8_mojibake(&mail.source),
        subject: fix_utf8_mojibake(&mail.subject),
        created_at: mail.created_at,
        raw: None,
        text: Some(text),
        html,
        codes,
        extracts: map_ai_extracts(mail.ai_extracts),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_detail_drops_raw_mime_and_returns_only_parsed_content() {
        let mail = mailbox_backends::tempmail::TempMailMessage {
            id: 7,
            source: "sender@example.invalid".into(),
            address: "recipient@example.invalid".into(),
            subject: "Fixture".into(),
            raw:
                "Subject: Fixture\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nvisible fixture"
                    .into(),
            created_at: "2026-01-01".into(),
            server_codes: Vec::new(),
            ai_extracts: Vec::new(),
        };
        let detail = detail_dto(mail).unwrap();
        assert!(detail.raw.is_none());
        assert!(detail.text.as_deref().unwrap().contains("visible fixture"));
        let json = serde_json::to_value(detail).unwrap();
        assert!(json["raw"].is_null());
    }

    #[test]
    fn global_configuration_requires_a_safe_worker_even_when_enabled() {
        let mut config = AppConfig::default();
        config.temp_mail.global_inbox_enabled = true;
        assert!(configured_client(&config).is_err());
        for worker in [
            "http://example.invalid",
            "https://user:password@example.invalid",
            "https://example.invalid/foreign",
        ] {
            config.temp_mail.worker_domain = Some(worker.into());
            assert!(configured_client(&config).is_err());
        }
    }
}
