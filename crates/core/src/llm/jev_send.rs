//! Jev 判定请求的三条传输实现。

use super::*;

/// 发送一批判定问题，返回**已归一**的 `answers`（`score` 统一为量规位置）。
///
/// 判定题之间互不可见、并行求解，因此「一次请求多题」是官方推荐的批量形态：
/// 多封邮件各占一个命名问题（`state` 用同名字段承载各自文本）。
///
/// ⚠️ 每题 `instructions` 必须显式引用自己的 state 键（如 `` `m1` ``）：
/// 实测若只说「这封邮件」，模型会对同批所有题给出同一个答案。
///
/// # Errors
///
/// 取 token 失败、HTTP 失败、鉴权失败、响应非法或网关报错时返回结构化错误。
pub async fn send_jev_questions(
    config: &JevClientConfig,
    api_key: Option<&str>,
    state: &Value,
    questions: &Value,
) -> AppResult<Value> {
    let mut answers = match config.protocol {
        JevProtocol::SystemOne => send_systemone(config, api_key, state, questions).await?,
        JevProtocol::EvaluationModel => {
            send_evaluation_model(config, api_key, state, questions).await?
        }
        JevProtocol::OpenAiChat => send_emulated(config, api_key, state, questions).await?,
    };
    crate::llm::scale_emulated_scores(questions, config.protocol, &mut answers);
    Ok(answers)
}

/// 原生 System One 传输。
async fn send_systemone(
    config: &JevClientConfig,
    api_key: Option<&str>,
    state: &Value,
    questions: &Value,
) -> AppResult<Value> {
    let payload = build_jev_systemone_payload(&config.model, state, questions)?;
    let body = post_json(config, api_key, &payload, &[], "JEV").await?;
    extract_jev_answers(&body)
}

/// `evaluation-model` 传输：模型名走 `ai-model-id` 头，body 不带 model。
async fn send_evaluation_model(
    config: &JevClientConfig,
    api_key: Option<&str>,
    state: &Value,
    questions: &Value,
) -> AppResult<Value> {
    let payload = build_jev_evaluation_model_payload(state, questions)?;
    let headers = [("ai-model-id", config.model.as_str())];
    let body = post_json(config, api_key, &payload, &headers, "JEV_EVAL").await?;
    extract_jev_answers(&body)
}

/// 模拟传输：OpenAI 兼容 chat + 严格 JSON 契约。
async fn send_emulated(
    config: &JevClientConfig,
    api_key: Option<&str>,
    state: &Value,
    questions: &Value,
) -> AppResult<Value> {
    let chat_model = config.emulation_model.as_deref().ok_or_else(|| {
        AppError::validation(
            "JEV_EMULATION_MODEL_MISSING",
            "openai-chat protocol requires emulation_model",
        )
    })?;
    let chat_config = LlmClientConfig {
        base_url: config.base_url.clone(),
        model: chat_model.to_owned(),
        timeout: config.timeout,
        requires_api_key: api_key.is_some(),
    };
    let mut request = build_jev_emulation_request(chat_model, state, questions, 4096)?;
    let content = match send_llm_chat_completion(&chat_config, api_key, &request).await {
        Ok(content) => content,
        Err(error) => {
            // 部分网关拒绝 response_format，去掉后重试一次。
            if !is_retryable_format_error(&error) {
                return Err(error);
            }
            request.response_format = None;
            send_llm_chat_completion(&chat_config, api_key, &request).await?
        }
    };
    let answers: Value = serde_json::from_str(&extract_json_object_from_text(&content)?)
        .map_err(|error| AppError::validation("JEV_EMULATED_JSON_INVALID", error.to_string()))?;
    Ok(answers)
}

/// 仅把「网关因 `response_format` 拒绝」判为可去掉格式重试。
fn is_retryable_format_error(error: &AppError) -> bool {
    match error {
        AppError::Network { message, .. } => {
            message.contains("response_format") || message.contains("400")
        }
        _ => false,
    }
}

/// 发送 JSON POST；`extra_headers` 追加在通用头之后。
async fn post_json(
    config: &JevClientConfig,
    api_key: Option<&str>,
    payload: &Value,
    extra_headers: &[(&str, &str)],
    log_tag: &str,
) -> AppResult<String> {
    static PERMITS: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
    let _permit = PERMITS
        .get_or_init(|| tokio::sync::Semaphore::new(JEV_MAX_INFLIGHT))
        .acquire()
        .await
        .map_err(|_| AppError::Internal {
            code: "JEV_QUEUE_CLOSED".to_owned(),
            message: "Jev queue closed".to_owned(),
            retryable: true,
        })?;
    let body = serde_json::to_string(payload).map_err(|error| AppError::Internal {
        code: "JEV_PAYLOAD_SERIALIZE_FAILED".to_owned(),
        message: error.to_string(),
        retryable: false,
    })?;
    let client = super::wire::pooled_http_client().map_err(|error| AppError::Network {
        code: format!("{log_tag}_CLIENT_BUILD_FAILED"),
        message: error.to_string(),
        retryable: true,
    })?;
    let mut builder = client
        .post(config.endpoint_url())
        .timeout(config.timeout)
        .header("content-type", "application/json")
        .header("user-agent", JEV_USER_AGENT)
        .body(body);
    if config.protocol == JevProtocol::EvaluationModel {
        for (name, value) in JEV_EVAL_HEADERS {
            builder = builder.header(name, value);
        }
    }
    for (name, value) in extra_headers {
        builder = builder.header(*name, *value);
    }
    if let Some(api_key) = api_key {
        builder = builder.bearer_auth(api_key);
    }
    let response = builder.send().await.map_err(|error| AppError::Network {
        code: format!("{log_tag}_HTTP_FAILED"),
        message: error.to_string(),
        retryable: true,
    })?;
    let status = response.status();
    let body = response.text().await.map_err(|error| AppError::Network {
        code: format!("{log_tag}_BODY_READ_FAILED"),
        message: error.to_string(),
        retryable: true,
    })?;
    if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
        return Err(AppError::Auth {
            code: format!("{log_tag}_AUTH_FAILED"),
            message: "Jev endpoint rejected credentials".to_owned(),
            retryable: false,
        });
    }
    if !status.is_success() {
        return Err(AppError::Network {
            code: format!("{log_tag}_HTTP_STATUS_FAILED"),
            message: format!(
                "Jev endpoint returned HTTP {status}: {}",
                body.chars().take(200).collect::<String>()
            ),
            retryable: status.is_server_error()
                || status == StatusCode::TOO_MANY_REQUESTS
                || status == StatusCode::UNPROCESSABLE_ENTITY,
        });
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_error_detection_is_narrow() {
        let format = AppError::Network {
            code: "X".to_owned(),
            message: "returned HTTP 400 Bad Request: response_format unsupported".to_owned(),
            retryable: false,
        };
        assert!(is_retryable_format_error(&format));
        let auth = AppError::Auth {
            code: "X".to_owned(),
            message: "rejected".to_owned(),
            retryable: false,
        };
        assert!(!is_retryable_format_error(&auth));
        let timeout = AppError::Network {
            code: "X".to_owned(),
            message: "operation timed out".to_owned(),
            retryable: true,
        };
        assert!(!is_retryable_format_error(&timeout));
    }
}
