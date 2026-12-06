// `system/jev` 子领域的 helper 函数，与 `system/llm.rs` 同级。
#![allow(clippy::wildcard_imports)]
use crate::*;

/// Jev 判定网关 API key 的 keyring target（app-level，nil UUID）。
pub(crate) fn jev_api_key_target() -> CredentialTarget {
    CredentialTarget::new(Uuid::nil(), CredentialKind::JevApiKey)
}

/// 读取 Jev 配置的 IPC 投影（不含 key 明文，只给 `has_api_key`）。
pub(crate) fn jev_config_status_from_config(
    config: &AppConfig,
    secrets: &impl SecretStore,
) -> Result<JevConfigStatusDto, String> {
    let jev = &config.jev;
    Ok(JevConfigStatusDto {
        enabled: jev.enabled,
        protocol: jev.protocol.clone(),
        base_url: jev.effective_base_url().to_owned(),
        model: jev.effective_model().to_owned(),
        emulation_model: jev.emulation_model.clone(),
        timeout_secs: jev.timeout_secs,
        max_input_chars: jev.max_input_chars,
        batch_size: jev.batch_size,
        concurrency: jev.concurrency,
        max_per_round: jev.max_per_round,
        sweep_interval_secs: jev.sweep_interval_secs,
        has_api_key: secrets
            .get_secret(&jev_api_key_target())
            .map_err(|error| error.to_string())?
            .is_some(),
        // 判定通道不依赖 `llm.enabled`，但仍要求已确认 AI 外发隐私声明。
        privacy_notice_acknowledged: config.llm.privacy_notice_acknowledged,
        default_base_url: mailbox_core::JEV_DEFAULT_BASE_URL.to_owned(),
        default_model: mailbox_core::JEV_DEFAULT_MODEL.to_owned(),
        alternate_base_url: mailbox_core::JEV_ALTERNATE_BASE_URL.to_owned(),
        alternate_model: mailbox_core::JEV_ALTERNATE_MODEL.to_owned(),
    })
}

/// 把前端提交的配置写入 `AppConfig.jev`（key 单独写 keyring）。
///
/// 数值域在 DTO 的 `clamped()` 里收敛；这里只做协议与 URL 的合法性校验，
/// 非法输入直接拒绝，不落库——免得留下「看起来存了、跑起来才炸」的配置。
pub(crate) fn apply_jev_config(
    config: &mut AppConfig,
    secrets: &impl SecretStore,
    request: JevConfigSetRequestDto,
) -> Result<(), AppError> {
    let mut next = request;
    next.clamp();
    // 用生效后的值构造一次客户端配置做校验（协议名、URL、model、emulation_model）。
    let candidate = AppConfig {
        jev: next.clone().into_config(),
        ..config.clone()
    };
    let client = candidate.jev.client_config()?;
    let requested_api_key = next
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if next.enabled {
        if !config.llm.privacy_notice_acknowledged
            && !next.acknowledge_privacy_notice.unwrap_or(false)
        {
            return Err(AppError::validation(
                "JEV_PRIVACY_NOTICE_REQUIRED",
                "AI 隐私声明尚未确认，不能开启 Jev 外发",
            ));
        }
        let has_key = requested_api_key.is_some()
            || secrets
                .get_secret(&jev_api_key_target())?
                .is_some_and(|value| !value.trim().is_empty());
        // openai-chat 走本地/匿名网关时可能不需要 key；其余通道必须有。
        if !has_key && client.protocol != mailbox_core::JevProtocol::OpenAiChat {
            return Err(AppError::validation(
                "JEV_API_KEY_MISSING",
                "Jev 判定网关需要 API key",
            ));
        }
    }
    if next.acknowledge_privacy_notice.unwrap_or(false) {
        config.llm.privacy_notice_acknowledged = true;
    }
    if next.clear_api_key.unwrap_or(false) {
        secrets.delete_secret(&jev_api_key_target())?;
    } else if let Some(api_key) = requested_api_key {
        secrets.set_secret(&jev_api_key_target(), api_key)?;
    }
    config.jev = next.into_config();
    Ok(())
}
