//! Jev（TypeSafe System One）判定客户端：协议无关的配置、请求构造与响应归一。
//!
//! 支持三类网关，均可由 `settings.json` 的 `jev.protocol` 切换：
//! - `systemone`：原生判定协议，`POST {base}/systemone`，模型随 body 走。
//!   实测可用：`https://opencode.ai/zen/v1`（`jev-1.13-free`）、
//!   `https://api.commandcode.ai/provider/v1`（`typesafe/jev`）。
//! - `evaluation-model`：Jev 原协议，`POST {base}/v4/ai/evaluation-model`，模型走 `ai-model-id` 头。
//! - `openai-chat`：没有判定路由的 `OpenAI` 兼容网关，用 chat 模型按严格 JSON 契约模拟。
//!   该通道概率**未经 System One 校准**，仅适合粗判定。
//!
//! 三条通道的 `answers` 在 [`normalize_jev_answers`] 中归一为同一契约：
//! `{问题名: {"type":"score","position":<量规位置>,"probabilities":{标签:概率},"confidence":..}}`，
//! 下游（含 [`super::parse_jev_score`]）只需处理这一种形状。

use super::*;

/// 判定请求的并行上限：跨调用共享，避免批量流水线叠加放大并发。
pub(crate) const JEV_MAX_INFLIGHT: usize = 4;

/// Cloudflare 前置网关会拦非常规 UA，统一伪装 curl 指纹。
pub(crate) const JEV_USER_AGENT: &str = "curl/8.7.1";

/// `evaluation-model` 协议要求的网关头（缺失会被判 400 协议版本不兼容）。
pub(crate) const JEV_EVAL_HEADERS: [(&str, &str); 3] = [
    ("ai-evaluation-model-specification-version", "4"),
    ("ai-gateway-protocol-version", "0.0.1"),
    ("ai-gateway-auth-method", "api-key"),
];

/// 模拟通道的 system prompt。
pub(crate) const JEV_EMULATION_SYSTEM: &str = "You are a calibrated judgment engine. \
Answer only with a single JSON object, no prose, no markdown fences.";

/// Jev 网关协议。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JevProtocol {
    /// 原生 System One 判定协议。
    SystemOne,
    /// 原始 Jev 协议（Vercel `AI Gateway` 形态）。
    EvaluationModel,
    /// chat completions + JSON 契约模拟。
    OpenAiChat,
}

impl JevProtocol {
    /// 配置文件中的稳定写法。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SystemOne => "systemone",
            Self::EvaluationModel => "evaluation-model",
            Self::OpenAiChat => "openai-chat",
        }
    }

    /// 解析配置写法，兼容常见别名（下划线、`emulated`、`native` 等）。
    ///
    /// # Errors
    ///
    /// 未知协议名时返回校验错误。
    pub fn parse(value: &str) -> AppResult<Self> {
        let normalized = value.trim().to_ascii_lowercase().replace('_', "-");
        match normalized.as_str() {
            "" | "systemone" | "system-one" | "native" => Ok(Self::SystemOne),
            "evaluation-model" | "evaluationmodel" | "jev" | "vercel" => Ok(Self::EvaluationModel),
            "openai-chat" | "openai" | "chat" | "emulated" | "emulate-jev" => Ok(Self::OpenAiChat),
            other => Err(AppError::validation(
                "JEV_PROTOCOL_UNKNOWN",
                format!("unsupported Jev protocol: {other}"),
            )),
        }
    }

    /// 该通道的 score 概率是否经 System One 校准。
    #[must_use]
    pub const fn is_calibrated(self) -> bool {
        !matches!(self, Self::OpenAiChat)
    }
}

/// 判定客户端配置。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JevClientConfig {
    /// 网关协议。
    pub protocol: JevProtocol,
    /// 网关 base URL（相对路径自动拼接；构造时补齐尾部 `/`）。
    pub base_url: Url,
    /// 判定模型名。
    pub model: String,
    /// `openai-chat` 通道实际调用的 chat 模型；其他通道忽略。
    pub emulation_model: Option<String>,
    /// 请求超时。
    pub timeout: Duration,
}

impl JevClientConfig {
    /// 由原始配置构造，base URL 先做尾斜杠规范化。
    ///
    /// # Errors
    ///
    /// base URL 无法解析、判定模型名为空，或 `openai-chat` 通道未给出 chat 模型时返回错误。
    pub fn parse(
        protocol: JevProtocol,
        base_url: &str,
        model: &str,
        emulation_model: Option<&str>,
        timeout: Duration,
    ) -> AppResult<Self> {
        let parsed = parse_base_url(base_url).map_err(|()| {
            AppError::validation("JEV_BASE_URL_INVALID", "Jev base URL is not a valid URL")
        })?;
        let model = model.trim();
        if model.is_empty() {
            return Err(AppError::validation(
                "JEV_MODEL_EMPTY",
                "Jev model name is required",
            ));
        }
        let emulation_model = emulation_model
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        if protocol == JevProtocol::OpenAiChat && emulation_model.is_none() {
            return Err(AppError::validation(
                "JEV_EMULATION_MODEL_MISSING",
                "openai-chat protocol requires emulation_model",
            ));
        }
        Ok(Self {
            protocol,
            base_url: parsed,
            model: model.to_owned(),
            emulation_model,
            timeout,
        })
    }

    /// 按协议拼接端点 URL。
    ///
    /// base URL 须包含网关的版本前缀（例如 `https://opencode.ai/zen/v1`）。
    #[must_use]
    pub fn endpoint_url(&self) -> Url {
        let path = match self.protocol {
            JevProtocol::SystemOne => "systemone",
            JevProtocol::EvaluationModel => "v4/ai/evaluation-model",
            JevProtocol::OpenAiChat => "chat/completions",
        };
        self.base_url
            .join(path)
            .unwrap_or_else(|_| self.base_url.clone())
    }
}

/// 题目 `criteria` 的档位数量；非数组时返回 0。
#[must_use]
pub fn criteria_levels(question: &Value) -> usize {
    question
        .get("criteria")
        .and_then(Value::as_array)
        .map_or(0, Vec::len)
}

/// 构造原生 System One 请求体 `{model, state, questions}`。
///
/// # Errors
///
/// `questions` 非对象或为空时返回校验错误——判定协议要求每题一个命名问题。
pub fn build_jev_systemone_payload(
    model: &str,
    state: &Value,
    questions: &Value,
) -> AppResult<Value> {
    ensure_questions(questions)?;
    Ok(json!({ "model": model, "state": state, "questions": questions }))
}

/// 构造 `evaluation-model` 请求体 `{state, questions}`（模型走 `ai-model-id` 头）。
///
/// # Errors
///
/// `questions` 非对象或为空时返回校验错误。
pub fn build_jev_evaluation_model_payload(state: &Value, questions: &Value) -> AppResult<Value> {
    ensure_questions(questions)?;
    Ok(json!({ "state": state, "questions": questions }))
}

/// 构造模拟通道的 user prompt（严格 JSON 契约，形状与 System One 答案同构）。
///
/// # Errors
///
/// `questions` 非对象或为空时返回校验错误。
pub fn build_jev_emulation_prompt(state: &Value, questions: &Value) -> AppResult<String> {
    ensure_questions(questions)?;
    let state_text = state.as_str().map_or_else(
        || serde_json::to_string(state).unwrap_or_default(),
        str::to_owned,
    );
    let questions_text = serde_json::to_string_pretty(questions).unwrap_or_default();
    Ok(format!(
        "state:\n{state_text}\n\nquestions:\n{questions_text}\n\n\
         Return one JSON object whose keys are the question names above and whose values are:\n\
         - score: {{\"type\": \"score\", \"score\": <float 0..1>, \
         \"probabilities\": {{\"<criteria key>\": <float 0..1>, ...}}}}\n\
         Probabilities within one question must sum to 1 and must reflect your honest confidence. \
         Judge only from state; never invent facts."
    ))
}

/// 构造模拟通道的 chat 请求。
///
/// # Errors
///
/// `questions` 非对象或为空时返回校验错误。
pub fn build_jev_emulation_request(
    model: &str,
    state: &Value,
    questions: &Value,
    max_tokens: u32,
) -> AppResult<LlmChatRequest> {
    let prompt = build_jev_emulation_prompt(state, questions)?;
    let mut request = LlmChatRequest::chat(
        model,
        vec![
            LlmChatMessage::new(LlmRole::System, JEV_EMULATION_SYSTEM),
            LlmChatMessage::new(LlmRole::User, prompt),
        ],
        max_tokens,
        "0",
    );
    request.response_format = Some(response_format_json_object());
    Ok(request)
}

fn ensure_questions(questions: &Value) -> AppResult<()> {
    if questions.as_object().is_none_or(serde_json::Map::is_empty) {
        return Err(AppError::validation(
            "JEV_QUESTIONS_EMPTY",
            "Jev questions must be a non-empty object",
        ));
    }
    Ok(())
}

/// 从判定网关响应体里取出 `answers`（含把 200 + `error` 包装冒泡为错误）。
///
/// # Errors
///
/// 响应不是 JSON、网关回错误包装、或缺 `answers` 对象时返回结构化错误。
pub fn extract_jev_answers(body: &str) -> AppResult<Value> {
    let value: Value = serde_json::from_str(body)
        .map_err(|error| AppError::validation("JEV_RESPONSE_JSON_INVALID", error.to_string()))?;
    if let Some(message) = value
        .pointer("/error/message")
        .and_then(Value::as_str)
        .or_else(|| value.get("error").and_then(Value::as_str))
    {
        return Err(AppError::Network {
            code: "JEV_GATEWAY_ERROR".to_owned(),
            message: message.chars().take(300).collect::<String>(),
            retryable: true,
        });
    }
    value
        .get("answers")
        .filter(|answers| answers.is_object())
        .cloned()
        .ok_or_else(|| {
            AppError::validation("JEV_ANSWERS_MISSING", "Jev response has no answers object")
        })
}

/// 把模拟通道返回的 0..1 `score` 折算成量规位置，统一成原生契约。
///
/// 原生通道的 `score` 本身就是量规位置（实测两条网关一致），只有模拟通道按契约返回
/// 归一化值，因此这里仅对 `openai-chat` 生效。
pub(crate) fn scale_emulated_scores(questions: &Value, protocol: JevProtocol, answers: &mut Value) {
    if protocol != JevProtocol::OpenAiChat {
        return;
    }
    let Some(question_map) = questions.as_object() else {
        return;
    };
    for (name, question) in question_map {
        let levels = criteria_levels(question);
        if levels < 2 {
            continue;
        }
        let Some(answer) = answers.get_mut(name).and_then(Value::as_object_mut) else {
            continue;
        };
        let Some(score) = answer.get("score").and_then(Value::as_f64) else {
            continue;
        };
        let max = u32::try_from(levels.saturating_sub(1)).unwrap_or(u32::MAX);
        let gauge = (score * f64::from(max)).clamp(0.0, f64::from(max));
        answer.insert("score".to_owned(), json!(gauge));
        answer.insert("emulated".to_owned(), json!(true));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(protocol: JevProtocol) -> JevClientConfig {
        JevClientConfig::parse(
            protocol,
            "https://opencode.ai/zen/v1",
            "jev-1.13-free",
            Some("gpt-4o-mini"),
            Duration::from_secs(5),
        )
        .expect("config parses")
    }

    #[test]
    fn protocol_names_round_trip_and_aliases_resolve() {
        for protocol in [
            JevProtocol::SystemOne,
            JevProtocol::EvaluationModel,
            JevProtocol::OpenAiChat,
        ] {
            assert_eq!(
                JevProtocol::parse(protocol.as_str()).expect("parses"),
                protocol
            );
        }
        assert_eq!(
            JevProtocol::parse("evaluation_model").expect("alias"),
            JevProtocol::EvaluationModel
        );
        assert_eq!(
            JevProtocol::parse("Emulated").expect("alias"),
            JevProtocol::OpenAiChat
        );
        assert!(JevProtocol::parse("nope").is_err());
    }

    #[test]
    fn endpoints_follow_protocol_and_keep_base_path() {
        assert_eq!(
            config(JevProtocol::SystemOne).endpoint_url().as_str(),
            "https://opencode.ai/zen/v1/systemone"
        );
        assert_eq!(
            config(JevProtocol::EvaluationModel).endpoint_url().as_str(),
            "https://opencode.ai/zen/v1/v4/ai/evaluation-model"
        );
        assert_eq!(
            config(JevProtocol::OpenAiChat).endpoint_url().as_str(),
            "https://opencode.ai/zen/v1/chat/completions"
        );
    }

    #[test]
    fn openai_chat_requires_emulation_model() {
        assert!(
            JevClientConfig::parse(
                JevProtocol::OpenAiChat,
                "https://example.test/v1",
                "jev",
                None,
                Duration::from_secs(5)
            )
            .is_err()
        );
    }

    #[test]
    fn payloads_split_model_between_body_and_header() {
        let state = json!({ "m1": "主题：验证码" });
        let questions = json!({ "m1": { "type": "score", "criteria": ["a", "b"] } });
        let systemone =
            build_jev_systemone_payload("jev-1.13-free", &state, &questions).expect("payload");
        assert_eq!(systemone["model"], "jev-1.13-free");
        assert_eq!(systemone["state"]["m1"], "主题：验证码");

        let evaluation = build_jev_evaluation_model_payload(&state, &questions).expect("payload");
        assert!(evaluation.get("model").is_none(), "模型走 ai-model-id 头");
        assert_eq!(evaluation["questions"]["m1"]["type"], "score");
    }

    #[test]
    fn empty_questions_are_rejected() {
        assert!(build_jev_systemone_payload("jev", &json!({}), &json!({})).is_err());
        assert!(build_jev_emulation_prompt(&json!({}), &json!({})).is_err());
    }

    #[test]
    fn gateway_error_wrapped_in_200_is_surfaced() {
        let error = extract_jev_answers(r#"{"error":{"message":"Endpoint is unavailable."}}"#)
            .expect_err("错误必须冒泡");
        assert!(error.to_string().contains("Endpoint is unavailable"));
        assert!(extract_jev_answers("not json").is_err());
        assert!(extract_jev_answers(r#"{"model":"x"}"#).is_err());
    }

    #[test]
    fn emulated_scores_are_scaled_to_gauge_only_for_chat_protocol() {
        let questions =
            json!({ "m1": { "type": "score", "criteria": ["0", "1", "2", "3", "4", "5"] } });
        let mut emulated = json!({ "m1": { "type": "score", "score": 0.99 } });
        scale_emulated_scores(&questions, JevProtocol::OpenAiChat, &mut emulated);
        assert!((emulated["m1"]["score"].as_f64().unwrap_or_default() - 4.95).abs() < 1e-9);
        assert_eq!(emulated["m1"]["emulated"], true);

        let mut native = json!({ "m1": { "type": "score", "score": 4.95 } });
        scale_emulated_scores(&questions, JevProtocol::SystemOne, &mut native);
        assert!((native["m1"]["score"].as_f64().unwrap_or_default() - 4.95).abs() < 1e-9);
    }
}
