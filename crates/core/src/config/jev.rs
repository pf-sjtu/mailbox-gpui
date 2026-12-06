use super::*;
use crate::llm::{JevClientConfig, JevProtocol};

/// Jev（TypeSafe System One）自动分级配置。API key 入 keyring，不写入配置文件。
///
/// 与 [`crate::LlmConfig`] 相互独立：LLM 负责「总结 + 权威重要度」，
/// Jev 负责「低成本先验重要度」，后者会被前者覆盖且覆盖后不再触发。
/// 默认关闭，需显式开启（外发到第三方判定网关属隐私敏感行为）。
///
/// 网关完全可配置：`protocol` 选传输形态，`base_url` / `model` / `emulation_model`
/// 指向任意兼容网关，内置默认值只是「开箱可用」的起点，不构成限制。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JevConfig {
    /// 自动分级总开关。默认关：启用即代表同意把邮件文本外发给判定网关。
    #[serde(default)]
    pub enabled: bool,
    /// 传输协议：`systemone` / `evaluation-model` / `openai-chat`。
    #[serde(default = "default_jev_protocol")]
    pub protocol: String,
    /// 网关 base URL（含版本前缀；`systemone` 等相对路径自动拼接）。
    #[serde(default = "default_jev_base_url")]
    pub base_url: String,
    /// 判定模型名。
    #[serde(default = "default_jev_model")]
    pub model: String,
    /// `openai-chat` 协议实际调用的 chat 模型；其他协议忽略。
    #[serde(default)]
    pub emulation_model: Option<String>,
    /// 请求超时秒数。
    #[serde(default = "default_jev_timeout_secs")]
    pub timeout_secs: u64,
    /// 单封送入判定模型的字符上限（超出即截断，并在记录里标 `truncated`）。
    #[serde(default = "default_jev_max_input_chars")]
    pub max_input_chars: usize,
    /// 单次请求合并的邮件数（判定题之间互不可见，可安全批量）。
    #[serde(default = "default_jev_batch_size")]
    pub batch_size: u32,
    /// 请求并行度。
    #[serde(default = "default_jev_concurrency")]
    pub concurrency: u32,
    /// 每轮最多处理的邮件数（成本闸门；心跳周期会持续续跑剩余部分）。
    #[serde(default = "default_jev_max_per_round")]
    pub max_per_round: u32,
    /// 心跳兜底扫描间隔秒数（覆盖漏唤醒路径）。
    #[serde(default = "default_jev_sweep_interval_secs")]
    pub sweep_interval_secs: u64,
}

impl Default for JevConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            protocol: default_jev_protocol(),
            base_url: default_jev_base_url(),
            model: default_jev_model(),
            emulation_model: None,
            timeout_secs: default_jev_timeout_secs(),
            max_input_chars: default_jev_max_input_chars(),
            batch_size: default_jev_batch_size(),
            concurrency: default_jev_concurrency(),
            max_per_round: default_jev_max_per_round(),
            sweep_interval_secs: default_jev_sweep_interval_secs(),
        }
    }
}

impl JevConfig {
    /// 生效的 base URL：显式配置优先，否则用内置默认网关。
    #[must_use]
    pub fn effective_base_url(&self) -> &str {
        let trimmed = self.base_url.trim();
        if trimmed.is_empty() {
            JEV_DEFAULT_BASE_URL
        } else {
            trimmed
        }
    }

    /// 生效的模型名：显式配置优先，否则用内置默认模型。
    #[must_use]
    pub fn effective_model(&self) -> &str {
        let trimmed = self.model.trim();
        if trimmed.is_empty() {
            JEV_DEFAULT_MODEL
        } else {
            trimmed
        }
    }

    /// 生效的批量大小，至少 1。
    #[must_use]
    pub fn effective_batch_size(&self) -> usize {
        usize::try_from(self.batch_size.max(1)).unwrap_or(1)
    }

    /// 生效的并行度，至少 1。
    #[must_use]
    pub fn effective_concurrency(&self) -> usize {
        usize::try_from(self.concurrency.max(1)).unwrap_or(1)
    }

    /// 构造判定客户端配置。
    ///
    /// # Errors
    ///
    /// 协议名未知、base URL 非法、模型名为空，或 `openai-chat` 缺 chat 模型时返回错误。
    pub fn client_config(&self) -> AppResult<JevClientConfig> {
        JevClientConfig::parse(
            JevProtocol::parse(&self.protocol)?,
            self.effective_base_url(),
            self.effective_model(),
            self.emulation_model.as_deref(),
            std::time::Duration::from_secs(self.timeout_secs.max(1)),
        )
    }
}

/// 默认网关：OpenCode Zen 的 System One 通道（免费 Jev）。
pub const JEV_DEFAULT_BASE_URL: &str = "https://opencode.ai/zen/v1";

/// 默认模型：OpenCode Zen 免费 Jev。
pub const JEV_DEFAULT_MODEL: &str = "jev-1.13-free";

/// 备选网关：CommandCode 原生 System One（默认免费通道失效时的备用）。
pub const JEV_ALTERNATE_BASE_URL: &str = "https://api.commandcode.ai/provider/v1";

/// 备选模型：CommandCode 上的 `typesafe/jev`。
pub const JEV_ALTERNATE_MODEL: &str = "typesafe/jev";

/// 默认传输协议。
#[must_use]
pub fn default_jev_protocol() -> String {
    "systemone".to_owned()
}

#[must_use]
pub fn default_jev_base_url() -> String {
    JEV_DEFAULT_BASE_URL.to_owned()
}

#[must_use]
pub fn default_jev_model() -> String {
    JEV_DEFAULT_MODEL.to_owned()
}

pub(crate) const fn default_jev_timeout_secs() -> u64 {
    45
}

pub(crate) const fn default_jev_max_input_chars() -> usize {
    // 实测：约 6 万字符正文可通过 System One；20 万字符报 max_tokens_exceeded。
    60_000
}

pub(crate) const fn default_jev_batch_size() -> u32 {
    5
}

pub(crate) const fn default_jev_concurrency() -> u32 {
    2
}

pub(crate) const fn default_jev_max_per_round() -> u32 {
    200
}

pub(crate) const fn default_jev_sweep_interval_secs() -> u64 {
    300
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_point_at_opencode_free() {
        let config = JevConfig::default();
        assert!(!config.enabled, "外发功能默认关闭");
        assert_eq!(config.effective_base_url(), JEV_DEFAULT_BASE_URL);
        assert_eq!(config.effective_model(), JEV_DEFAULT_MODEL);
        let client = config.client_config().expect("默认配置可构造客户端");
        assert_eq!(client.protocol, JevProtocol::SystemOne);
    }

    #[test]
    fn gateway_is_swappable_by_config() {
        let config = JevConfig {
            protocol: "evaluation-model".to_owned(),
            base_url: "https://ai-gateway.example.test/".to_owned(),
            model: "anthropic/claude-sonnet-4".to_owned(),
            ..JevConfig::default()
        };
        let client = config.client_config().expect("可构造");
        assert_eq!(client.protocol, JevProtocol::EvaluationModel);
        assert_eq!(
            client.endpoint_url().as_str(),
            "https://ai-gateway.example.test/v4/ai/evaluation-model"
        );
    }

    #[test]
    fn empty_base_url_and_model_fall_back_to_defaults() {
        let config = JevConfig {
            base_url: "  ".to_owned(),
            model: String::new(),
            ..JevConfig::default()
        };
        assert_eq!(config.effective_base_url(), JEV_DEFAULT_BASE_URL);
        assert_eq!(config.effective_model(), JEV_DEFAULT_MODEL);
    }

    #[test]
    fn unknown_protocol_is_rejected() {
        let config = JevConfig {
            protocol: "nope".to_owned(),
            ..JevConfig::default()
        };
        assert!(config.client_config().is_err());
    }
}
