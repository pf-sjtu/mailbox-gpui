use super::*;

static REQUESTS: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();

/// 客户端只持有通用传输配置；鉴权、URL 和超时仍由每个请求独立设置。
pub(super) fn pooled_http_client() -> Result<&'static Client, reqwest::Error> {
    static CLIENT: std::sync::OnceLock<Client> = std::sync::OnceLock::new();
    if let Some(client) = CLIENT.get() {
        return Ok(client);
    }
    let client = Client::builder().pool_max_idle_per_host(2).build()?;
    Ok(CLIENT.get_or_init(|| client))
}

/// 构造 `OpenAI` 兼容聊天 payload。
///
/// # Errors
///
/// 当消息为空或 temperature 不是有限数字字符串时返回校验错误。
pub fn build_llm_chat_completion_payload(request: &LlmChatRequest) -> AppResult<Value> {
    if request.messages.is_empty() {
        return Err(AppError::validation(
            "LLM_MESSAGES_EMPTY",
            "at least one chat message is required",
        ));
    }
    let temperature: f32 = request.temperature.parse().map_err(|_| {
        AppError::validation("LLM_TEMPERATURE_INVALID", "temperature must be a number")
    })?;
    if !temperature.is_finite() {
        return Err(AppError::validation(
            "LLM_TEMPERATURE_INVALID",
            "temperature must be finite",
        ));
    }
    let mut payload = json!({
        "model": request.model,
        "messages": request.messages.iter().map(|message| {
            json!({
                "role": message.role.as_str(),
                "content": message.content,
            })
        }).collect::<Vec<_>>(),
        "max_tokens": request.max_tokens,
        "temperature": temperature,
    });
    if let Some(tools) = &request.tools {
        payload["tools"] = serde_json::to_value(tools).map_err(|error| AppError::Internal {
            code: "LLM_TOOLS_SERIALIZE_FAILED".to_owned(),
            message: error.to_string(),
            retryable: false,
        })?;
    }
    if let Some(tool_choice) = &request.tool_choice {
        payload["tool_choice"] = tool_choice.clone();
    }
    if let Some(response_format) = &request.response_format {
        payload["response_format"] = response_format.clone();
    }
    Ok(payload)
}

/// 强制调用指定 function 的 `tool_choice`。
#[must_use]
pub fn tool_choice_function(name: &str) -> Value {
    json!({
        "type": "function",
        "function": { "name": name }
    })
}

/// JSON object 响应格式（OpenAI 兼容 fallback）。
#[must_use]
pub fn response_format_json_object() -> Value {
    json!({ "type": "json_object" })
}

/// 调用 `OpenAI` 兼容 `/chat/completions`，返回原始响应体。
///
/// # Errors
///
/// 当 HTTP 构造、请求、鉴权失败时返回结构化错误。
pub async fn send_llm_chat_completion_raw(
    config: &LlmClientConfig,
    api_key: Option<&str>,
    request: &LlmChatRequest,
) -> AppResult<String> {
    send_llm_chat_completion_attempt(config, api_key, request, &|| Ok(()))
        .await
        .map_err(DispatchError::into_app_error)
}

enum DispatchError {
    Denied(AppError),
    Request(AppError),
}

impl DispatchError {
    fn into_app_error(self) -> AppError {
        match self {
            Self::Denied(error) | Self::Request(error) => error,
        }
    }

    fn fallback_response(result: Result<String, Self>) -> AppResult<Option<String>> {
        match result {
            Ok(raw) => Ok(Some(raw)),
            Err(Self::Request(_)) => Ok(None),
            Err(Self::Denied(error)) => Err(error),
        }
    }
}

impl From<AppError> for DispatchError {
    fn from(error: AppError) -> Self {
        Self::Request(error)
    }
}

async fn send_llm_chat_completion_attempt(
    config: &LlmClientConfig,
    api_key: Option<&str>,
    request: &LlmChatRequest,
    before_send: &impl Fn() -> AppResult<()>,
) -> Result<String, DispatchError> {
    // 所有结构化 fallback 与自由文本调用共享限额，防多 job 叠加放大并发。
    let _permit = REQUESTS
        .get_or_init(|| tokio::sync::Semaphore::new(2))
        .acquire()
        .await
        .map_err(|_| AppError::Internal {
            code: "LLM_QUEUE_CLOSED".into(),
            message: "LLM queue closed".into(),
            retryable: true,
        })?;
    let builder = build_chat_request(config, api_key, request);
    // 等到 HTTP 名额并准备完请求后再校验，拒绝时既不 POST 也不降级重试。
    before_send().map_err(DispatchError::Denied)?;
    let response = builder?.send().await.map_err(|error| AppError::Network {
        code: "LLM_HTTP_FAILED".to_owned(),
        message: error.to_string(),
        retryable: true,
    })?;
    let status = response.status();
    let body = response.text().await.map_err(|error| AppError::Network {
        code: "LLM_BODY_READ_FAILED".to_owned(),
        message: error.to_string(),
        retryable: true,
    })?;
    if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
        return Err(AppError::Auth {
            code: "LLM_AUTH_FAILED".to_owned(),
            message: "LLM endpoint rejected credentials".to_owned(),
            retryable: false,
        }
        .into());
    }
    if !status.is_success() {
        return Err(AppError::Network {
            code: "LLM_HTTP_STATUS_FAILED".to_owned(),
            message: format!(
                "LLM endpoint returned HTTP {status}: {}",
                body.chars().take(200).collect::<String>()
            ),
            retryable: status.is_server_error(),
        }
        .into());
    }
    Ok(body)
}

fn build_chat_request(
    config: &LlmClientConfig,
    api_key: Option<&str>,
    request: &LlmChatRequest,
) -> AppResult<reqwest::RequestBuilder> {
    if config.requires_api_key && api_key.is_none() {
        return Err(AppError::Auth {
            code: "LLM_API_KEY_MISSING".to_owned(),
            message: "LLM API key is required for the configured endpoint".to_owned(),
            retryable: false,
        });
    }
    let client = pooled_http_client().map_err(|error| AppError::Network {
        code: "LLM_CLIENT_BUILD_FAILED".to_owned(),
        message: error.to_string(),
        retryable: true,
    })?;
    let body =
        serde_json::to_string(&build_llm_chat_completion_payload(request)?).map_err(|error| {
            AppError::Internal {
                code: "LLM_PAYLOAD_SERIALIZE_FAILED".to_owned(),
                message: error.to_string(),
                retryable: false,
            }
        })?;
    let mut builder = client
        .post(config.chat_completions_url())
        .timeout(config.timeout)
        .header("content-type", "application/json")
        .body(body);
    if let Some(api_key) = api_key {
        builder = builder.bearer_auth(api_key);
    }
    Ok(builder)
}

/// 调用 `OpenAI` 兼容 `/chat/completions`，返回 assistant 文本 content。
///
/// # Errors
///
/// 当 HTTP 构造、请求、鉴权或响应解析失败时返回结构化错误。
pub async fn send_llm_chat_completion(
    config: &LlmClientConfig,
    api_key: Option<&str>,
    request: &LlmChatRequest,
) -> AppResult<String> {
    send_llm_chat_completion_guarded(config, api_key, request, || Ok(())).await
}

/// 在获得共享 HTTP 名额后、发送请求前执行调用方校验。
///
/// # Errors
///
/// 校验拒绝、HTTP 请求或响应解析失败时返回结构化错误。
pub async fn send_llm_chat_completion_guarded(
    config: &LlmClientConfig,
    api_key: Option<&str>,
    request: &LlmChatRequest,
    before_send: impl Fn() -> AppResult<()>,
) -> AppResult<String> {
    let body = send_llm_chat_completion_attempt(config, api_key, request, &before_send)
        .await
        .map_err(DispatchError::into_app_error)?;
    parse_llm_chat_completion_response(&body)
}

/// 优先 tool call → `json_object` → 正文抽 JSON，返回结构化 JSON 字符串。
///
/// `tool_name` 为强制 tool 名；`prefer_tools` 为 true 时先发 tools 请求。
///
/// # Errors
///
/// 当所有路径均无法得到合法 JSON 对象时返回错误。
#[allow(
    clippy::disallowed_methods,
    reason = "core 兼容入口复用带授权的传输实现"
)]
pub async fn send_llm_structured_json(
    config: &LlmClientConfig,
    api_key: Option<&str>,
    base: &LlmChatRequest,
    tool: &LlmToolDefinition,
) -> AppResult<String> {
    send_llm_structured_json_guarded(config, api_key, base, tool, || Ok(())).await
}

/// 发送结构化请求，在取得发送名额后校验每次 HTTP 请求的授权。
///
/// # Errors
///
/// 授权检查失败时立即返回，模型协议降级不会继续。也可能返回网络或响应解析错误。
pub async fn send_llm_structured_json_guarded(
    config: &LlmClientConfig,
    api_key: Option<&str>,
    base: &LlmChatRequest,
    tool: &LlmToolDefinition,
    before_send: impl Fn() -> AppResult<()>,
) -> AppResult<String> {
    let tool_name = tool.function.name.as_str();
    // JSON 语法合法不等于摘要有效；异常形态须继续降级，不能显示原始对象。
    let validate = |json: String| -> AppResult<String> {
        if tool_name == "submit_message_summary" {
            let value: Value = serde_json::from_str(&json).map_err(|_| {
                AppError::validation("LLM_STRUCTURED_OUTPUT_INVALID", "AI 总结格式无效，请重试")
            })?;
            let valid = value
                .get("bullets")
                .and_then(Value::as_array)
                .is_some_and(|items| {
                    (1..=3).contains(&items.len())
                        && items
                            .iter()
                            .all(|item| item.as_str().is_some_and(|text| !text.trim().is_empty()))
                });
            if !valid {
                return Err(AppError::validation(
                    "LLM_STRUCTURED_OUTPUT_INVALID",
                    "AI 未返回有效摘要，请重试",
                ));
            }
        }
        Ok(json)
    };

    // 1) tool use
    let mut tool_req = base.clone();
    tool_req.tools = Some(vec![tool.clone()]);
    tool_req.tool_choice = Some(tool_choice_function(tool_name));
    tool_req.response_format = None;
    if let Some(raw) = DispatchError::fallback_response(
        send_llm_chat_completion_attempt(config, api_key, &tool_req, &before_send).await,
    )? {
        if let Ok(args) = parse_llm_tool_call_arguments(&raw, tool_name).and_then(&validate) {
            return Ok(args);
        }
        // 有些端点忽略 tools 仍返回 content JSON
        if let Ok(content) = parse_llm_chat_completion_response(&raw)
            && let Ok(json) = extract_json_object_from_text(&content).and_then(&validate)
        {
            return Ok(json);
        }
    }

    let schema_hint = structured_json_hint_for_tool(tool_name);

    // 2) response_format json_object
    let mut json_req = base.clone();
    json_req.tools = None;
    json_req.tool_choice = None;
    json_req.response_format = Some(response_format_json_object());
    if let Some(system) = json_req
        .messages
        .iter_mut()
        .find(|m| m.role == LlmRole::System)
    {
        system.content.push_str("\n请只输出一个 JSON 对象。");
        system.content.push_str(&schema_hint);
    }
    if let Some(raw) = DispatchError::fallback_response(
        send_llm_chat_completion_attempt(config, api_key, &json_req, &before_send).await,
    )? {
        if let Ok(content) = parse_llm_chat_completion_response(&raw)
            && let Ok(json) = extract_json_object_from_text(&content).and_then(&validate)
        {
            return Ok(json);
        }
        if let Ok(json) = extract_json_object_from_text(&raw).and_then(&validate) {
            return Ok(json);
        }
    }

    // 3) 纯文本 + 抽 JSON
    let mut plain = base.clone();
    plain.tools = None;
    plain.tool_choice = None;
    plain.response_format = None;
    if let Some(system) = plain
        .messages
        .iter_mut()
        .find(|m| m.role == LlmRole::System)
    {
        system.content.push_str("\n请只输出一个 JSON 对象。");
        system.content.push_str(&schema_hint);
    }
    let raw = send_llm_chat_completion_attempt(config, api_key, &plain, &before_send)
        .await
        .map_err(DispatchError::into_app_error)?;
    let content = parse_llm_chat_completion_response(&raw)?;
    extract_json_object_from_text(&content).and_then(validate)
}

#[cfg(test)]
#[path = "wire_guard_tests.rs"]
mod guard_tests;

pub(crate) fn structured_json_hint_for_tool(tool_name: &str) -> String {
    match tool_name {
        "submit_inbox_summary" => {
            "字段：overview(string)、items(array of {title,detail,refs})。".to_owned()
        }
        "submit_message_summary" => "字段：bullets(string 数组，最多 3 条)。".to_owned(),
        "submit_thread_summary" => "字段：overview(string)、action_items(string 数组)。".to_owned(),
        "submit_draft_reply" => "字段：body(string，草稿正文)。".to_owned(),
        _ => format!("请符合 tool `{tool_name}` 的 parameters schema。"),
    }
}

/// 解析 `OpenAI` 兼容聊天响应中的文本 content。
///
/// # Errors
///
/// 当响应不是预期 JSON 结构时返回校验错误。
pub fn parse_llm_chat_completion_response(body: &str) -> AppResult<String> {
    let value: Value = serde_json::from_str(body)
        .map_err(|error| AppError::validation("LLM_RESPONSE_JSON_INVALID", error.to_string()))?;
    let content = value
        .pointer("/choices/0/message/content")
        .and_then(|v| {
            if v.is_null() {
                None
            } else {
                v.as_str()
                    .map(str::to_owned)
                    .or_else(|| Some(v.to_string()))
            }
        })
        .ok_or_else(|| {
            AppError::validation(
                "LLM_RESPONSE_CONTENT_MISSING",
                "first assistant message content is missing",
            )
        })?;
    Ok(content)
}

/// 从 `tool_calls` 中解析指定函数的 arguments JSON 字符串。
///
/// # Errors
///
/// 当无匹配 tool call 或 arguments 非法时返回错误。
pub fn parse_llm_tool_call_arguments(body: &str, tool_name: &str) -> AppResult<String> {
    let value: Value = serde_json::from_str(body)
        .map_err(|error| AppError::validation("LLM_RESPONSE_JSON_INVALID", error.to_string()))?;
    let tool_calls = value
        .pointer("/choices/0/message/tool_calls")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            AppError::validation("LLM_TOOL_CALLS_MISSING", "assistant tool_calls missing")
        })?;
    for call in tool_calls {
        let name = call
            .pointer("/function/name")
            .and_then(Value::as_str)
            .unwrap_or("");
        if name != tool_name {
            continue;
        }
        let args = call.pointer("/function/arguments").ok_or_else(|| {
            AppError::validation("LLM_TOOL_ARGS_MISSING", "function.arguments missing")
        })?;
        if let Some(s) = args.as_str() {
            // 校验是 JSON
            let _: Value = serde_json::from_str(s).map_err(|error| {
                AppError::validation("LLM_TOOL_ARGS_INVALID", error.to_string())
            })?;
            return Ok(s.to_owned());
        }
        return Ok(args.to_string());
    }
    Err(AppError::validation(
        "LLM_TOOL_CALL_NOT_FOUND",
        format!("tool call `{tool_name}` not found"),
    ))
}
