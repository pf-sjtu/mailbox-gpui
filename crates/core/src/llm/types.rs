use super::*;

pub(crate) const DEFAULT_OLLAMA_BASE_URL: &str = "http://127.0.0.1:11434/v1";
pub(crate) const DEFAULT_OLLAMA_MODEL: &str = "llama3.2";

/// `OpenAI` 兼容聊天消息角色。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LlmRole {
    /// system 指令。
    System,
    /// user 输入。
    User,
    /// assistant 输出。
    Assistant,
}

impl LlmRole {
    /// `OpenAI` 兼容 role 字符串。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::User => "user",
            Self::Assistant => "assistant",
        }
    }
}

/// `OpenAI` 兼容聊天消息。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LlmChatMessage {
    /// 消息角色。
    pub role: LlmRole,
    /// 消息内容。
    pub content: String,
}

impl LlmChatMessage {
    /// 构造聊天消息。
    #[must_use]
    pub fn new(role: LlmRole, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
        }
    }
}

/// function tool 定义（扁平 `OpenAI` tools 形态）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LlmFunctionDefinition {
    /// 函数名。
    pub name: String,
    /// 描述。
    pub description: String,
    /// JSON Schema parameters。
    pub parameters: Value,
}

/// `OpenAI` tools 数组中的单项。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LlmToolDefinition {
    /// 固定为 `function`。
    #[serde(rename = "type")]
    pub tool_type: String,
    /// 函数体。
    pub function: LlmFunctionDefinition,
}

impl LlmToolDefinition {
    /// 构造 function tool。
    #[must_use]
    pub fn function(
        name: impl Into<String>,
        description: impl Into<String>,
        parameters: Value,
    ) -> Self {
        Self {
            tool_type: "function".to_owned(),
            function: LlmFunctionDefinition {
                name: name.into(),
                description: description.into(),
                parameters,
            },
        }
    }
}

/// `OpenAI` 兼容聊天请求。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LlmChatRequest {
    /// 模型名。
    pub model: String,
    /// 消息列表。
    pub messages: Vec<LlmChatMessage>,
    /// 最大输出 token。
    pub max_tokens: u32,
    /// 温度；沿用配置中的字符串，避免浮点序列化差异。
    pub temperature: String,
    /// 可选 tools（tool use）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<LlmToolDefinition>>,
    /// 可选 `tool_choice`（如强制某函数）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_choice: Option<Value>,
    /// 可选 `response_format`（`json_object` / `json_schema`）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response_format: Option<Value>,
}

impl LlmChatRequest {
    /// 纯文本聊天请求（无 tools / `response_format`）。
    #[must_use]
    pub fn chat(
        model: impl Into<String>,
        messages: Vec<LlmChatMessage>,
        max_tokens: u32,
        temperature: impl Into<String>,
    ) -> Self {
        Self {
            model: model.into(),
            messages,
            max_tokens,
            temperature: temperature.into(),
            tools: None,
            tool_choice: None,
            response_format: None,
        }
    }
}

/// LLM 客户端运行时配置。API key 不在该结构中持久化。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmClientConfig {
    /// `OpenAI` 兼容 base URL。
    pub base_url: Url,
    /// 模型名。
    pub model: String,
    /// 请求超时。
    pub timeout: Duration,
    /// 是否需要 API key。Ollama 本地回退默认不需要。
    pub requires_api_key: bool,
}

impl LlmClientConfig {
    /// 从应用配置构造 LLM 客户端配置。
    ///
    /// # Panics
    ///
    /// 仅当内置默认 `Ollama` URL 常量被改坏时 panic。
    #[must_use]
    pub fn from_app_config(config: &AppConfig) -> Self {
        let base_url = config
            .llm
            .base_url
            .as_deref()
            .unwrap_or(DEFAULT_OLLAMA_BASE_URL);
        let parsed_base_url = parse_base_url(base_url).unwrap_or_else(|()| {
            parse_base_url(DEFAULT_OLLAMA_BASE_URL).expect("default URL is valid")
        });
        let model = config
            .llm
            .model
            .clone()
            .unwrap_or_else(|| DEFAULT_OLLAMA_MODEL.to_owned());
        let requires_api_key = !is_local_ollama_url(&parsed_base_url);
        Self {
            base_url: parsed_base_url,
            model,
            timeout: Duration::from_secs(config.llm.timeout_secs),
            requires_api_key,
        }
    }

    /// `/chat/completions` URL。
    ///
    /// # Panics
    ///
    /// 仅当固定相对路径 `chat/completions` 不可被 URL 库解析时 panic。
    #[must_use]
    pub fn chat_completions_url(&self) -> Url {
        self.base_url
            .join("chat/completions")
            .expect("base URL was parsed and relative path is valid")
    }
}
