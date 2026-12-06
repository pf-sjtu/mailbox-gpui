// system/llm 子领域的 helper 函数，从 system.rs 拆出。
#![allow(clippy::too_many_lines, clippy::too_many_arguments)]
#[allow(clippy::wildcard_imports)]
use crate::*;

pub(crate) fn llm_api_key_target() -> CredentialTarget {
    CredentialTarget::new(Uuid::nil(), CredentialKind::LlmApiKey)
}

pub(crate) fn llm_config_status_from_config(
    config: &AppConfig,
    secrets: &impl SecretStore,
) -> Result<LlmConfigStatusDto, String> {
    let runtime = LlmClientConfig::from_app_config(config);
    Ok(LlmConfigStatusDto {
        enabled: config.llm.enabled,
        privacy_notice_acknowledged: config.llm.privacy_notice_acknowledged,
        base_url: config.llm.base_url.clone(),
        model: config.llm.model.clone(),
        max_tokens: config.llm.max_tokens,
        temperature: config.llm.temperature.clone(),
        timeout_secs: config.llm.timeout_secs,
        summarize_max_input_chars: config.llm.summarize_max_input_chars,
        has_api_key: secrets
            .get_secret(&llm_api_key_target())
            .map_err(|error| error.to_string())?
            .is_some(),
        requires_api_key: runtime.requires_api_key,
    })
}

pub(crate) async fn update_llm_config(
    config: &mut AppConfig,
    secrets: &impl SecretStore,
    request: LlmConfigSetRequestDto,
    persist: bool,
) -> Result<LlmConfigTestDto, AppError> {
    validate_llm_config_request(&request)?;

    let previous_config = config.llm.clone();
    let previous_secret = secrets.get_secret(&llm_api_key_target())?;
    ensure_llm_privacy_notice(config, &request, persist)?;
    let acknowledge_privacy_notice = request.acknowledge_privacy_notice.unwrap_or(false);
    config.llm.enabled = request.enabled;
    if persist && request.enabled && acknowledge_privacy_notice {
        config.llm.privacy_notice_acknowledged = true;
    }
    config.llm.base_url = normalize_optional_string(request.base_url);
    config.llm.model = normalize_optional_string(request.model);
    config.llm.max_tokens = request.max_tokens;
    request
        .temperature
        .trim()
        .clone_into(&mut config.llm.temperature);
    config.llm.timeout_secs = request.timeout_secs;
    config.llm.summarize_max_input_chars = request.summarize_max_input_chars;

    let requested_api_key = normalize_optional_string(request.api_key);
    let clear_api_key = request.clear_api_key.unwrap_or(false);
    let effective_api_key = if clear_api_key {
        None
    } else {
        requested_api_key.clone().or(previous_secret)
    };
    let should_test = request.test_connection.unwrap_or(request.enabled);
    let test_result = if request.enabled || should_test {
        test_llm_config_connectivity(config, effective_api_key.as_deref()).await?
    } else {
        let runtime = LlmClientConfig::from_app_config(config);
        LlmConfigTestDto {
            ok: true,
            endpoint: runtime.chat_completions_url().to_string(),
            model: runtime.model,
            message: "LLM config saved without connectivity test because AI is disabled".to_owned(),
        }
    };

    if persist {
        if clear_api_key {
            secrets.delete_secret(&llm_api_key_target())?;
        } else if let Some(api_key) = requested_api_key {
            secrets.set_secret(&llm_api_key_target(), &api_key)?;
        }
    } else {
        config.llm = previous_config;
    }

    Ok(test_result)
}

pub(crate) fn ensure_llm_privacy_notice(
    config: &AppConfig,
    request: &LlmConfigSetRequestDto,
    persist: bool,
) -> Result<(), AppError> {
    if persist
        && request.enabled
        && !config.llm.privacy_notice_acknowledged
        && !request.acknowledge_privacy_notice.unwrap_or(false)
    {
        return Err(AppError::validation(
            "AI_PRIVACY_NOTICE_REQUIRED",
            "AI privacy notice must be acknowledged before enabling external content transfer",
        ));
    }
    Ok(())
}

pub(crate) fn validate_llm_config_request(
    request: &LlmConfigSetRequestDto,
) -> Result<(), AppError> {
    if request.max_tokens == 0 {
        return Err(AppError::validation(
            "LLM_MAX_TOKENS_INVALID",
            "max_tokens must be greater than 0",
        ));
    }
    if request.timeout_secs == 0 {
        return Err(AppError::validation(
            "LLM_TIMEOUT_INVALID",
            "timeout_secs must be greater than 0",
        ));
    }
    if request.summarize_max_input_chars == 0 {
        return Err(AppError::validation(
            "LLM_SUMMARIZE_LIMIT_INVALID",
            "summarize_max_input_chars must be greater than 0",
        ));
    }
    let temperature: f32 = request.temperature.trim().parse().map_err(|_| {
        AppError::validation("LLM_TEMPERATURE_INVALID", "temperature must be a number")
    })?;
    if !(0.0..=2.0).contains(&temperature) || !temperature.is_finite() {
        return Err(AppError::validation(
            "LLM_TEMPERATURE_INVALID",
            "temperature must be between 0 and 2",
        ));
    }
    if request
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .is_some_and(|base_url| {
            !(base_url.starts_with("http://") || base_url.starts_with("https://"))
                || base_url.contains(char::is_whitespace)
        })
    {
        return Err(AppError::validation(
            "LLM_BASE_URL_INVALID",
            "base_url must be an http(s) URL without whitespace",
        ));
    }
    Ok(())
}

pub(crate) async fn test_llm_config_connectivity(
    config: &AppConfig,
    api_key: Option<&str>,
) -> Result<LlmConfigTestDto, AppError> {
    let epoch = crate::model_lock_epoch();
    let runtime = LlmClientConfig::from_app_config(config);
    let request = LlmChatRequest::chat(
        runtime.model.clone(),
        vec![LlmChatMessage::new(
            LlmRole::User,
            "Reply with the single word ok.",
        )],
        8,
        "0",
    );
    let content =
        mailbox_core::send_llm_chat_completion_guarded(&runtime, api_key, &request, || {
            crate::check_model_dispatch(epoch)
        })
        .await?;
    Ok(LlmConfigTestDto {
        ok: true,
        endpoint: runtime.chat_completions_url().to_string(),
        model: runtime.model,
        message: content,
    })
}

pub(crate) fn normalize_optional_string(value: Option<String>) -> Option<String> {
    value
        .map(|item| item.trim().to_owned())
        .filter(|item| !item.is_empty())
}
