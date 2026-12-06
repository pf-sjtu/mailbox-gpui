//! 加密操作。

// 自动拆分自 main.rs 的领域命令模块。
// 依赖关系通过 `use super::*` 继承父模块（main.rs）的顶层 use。
#![allow(clippy::too_many_lines, clippy::too_many_arguments)]
#[allow(clippy::wildcard_imports)]
use super::*;

/// 新增或更新加密密钥。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn crypto_key_upsert(request: CryptoKeyUpsertRequestDto) -> Result<CryptoKeyDto, String> {
    let record = request.into_record()?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .upsert_crypto_key(&record)
        .map_err(|error| error.to_string())?;
    Ok(CryptoKeyDto::from_record(record))
}

/// 列出加密密钥。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn crypto_key_list(request: CryptoKeyListRequestDto) -> Result<Vec<CryptoKeyDto>, String> {
    let CryptoKeyListRequestDto { account_id } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    Ok(store
        .list_crypto_keys(account_id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(CryptoKeyDto::from_record)
        .collect())
}

/// 加密密钥设置信任。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn crypto_key_set_trust(request: CryptoKeyTrustRequestDto) -> Result<(), String> {
    let CryptoKeyTrustRequestDto {
        key_id,
        trust_level,
    } = request;
    let key_id = Uuid::parse_str(&key_id).map_err(|error| error.to_string())?;
    let trust_level = parse_crypto_trust_level(&trust_level)?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .update_crypto_key_trust(key_id, trust_level)
        .map_err(|error| error.to_string())
}

/// 收件人加密能力。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn recipient_crypto_capability(
    request: RecipientCryptoCapabilityRequestDto,
) -> Result<Option<CryptoKeyDto>, String> {
    let RecipientCryptoCapabilityRequestDto { account_id, email } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    Ok(store
        .recipient_crypto_capability(account_id, &email)
        .map_err(|error| error.to_string())?
        .map(CryptoKeyDto::from_record))
}

/// 邮件安全扫描。
#[must_use]
pub fn mail_security_scan(request: MailSecurityScanRequestDto) -> MailSecurityScanDto {
    let MailSecurityScanRequestDto { html } = request;
    MailSecurityScanDto::from_result(scan_mail_html_security(&html))
}

// === 以下 helper 函数从 main.rs 迁入 ===

pub(crate) fn parse_crypto_key_kind(value: &str) -> Result<CryptoKeyKind, String> {
    CryptoKeyKind::parse(value).ok_or_else(|| format!("unknown crypto key kind: {value}"))
}

pub(crate) fn parse_crypto_trust_level(value: &str) -> Result<CryptoTrustLevel, String> {
    CryptoTrustLevel::parse(value).ok_or_else(|| format!("unknown crypto trust level: {value}"))
}
