use super::*;

/// AI 自动分级流水线配置：同步后自动下载正文（仅文本部分）、自动总结 + 重要度、
/// 清理候选阈值与前端展示开关。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "流水线配置需要显式独立开关")]
pub struct AiTriageConfig {
    /// 同步后自动下载正文（仅文本部分）。
    #[serde(default = "default_ai_triage_true")]
    pub auto_download_enabled: bool,
    /// 正文齐后自动 AI 总结 + 重要度评分。
    #[serde(default = "default_ai_triage_true")]
    pub auto_summary_enabled: bool,
    /// 只处理 Inbox 中 `date_epoch >= now - scope_days * 86400` 的邮件。
    #[serde(default = "default_ai_triage_scope_days")]
    pub scope_days: u32,
    /// 正文下载并行度（跨账户；同账户串行）。
    #[serde(default = "default_ai_triage_concurrency")]
    pub body_concurrency: u32,
    /// LLM 请求并行度。
    #[serde(default = "default_ai_triage_concurrency")]
    pub llm_concurrency: u32,
    /// 清理候选：有效重要度 <= 该值。
    #[serde(default)]
    pub cleanup_threshold: u8,
    /// 清理流程中「保留」时重要度 +`keep_bonus`。
    #[serde(default = "default_ai_triage_keep_bonus")]
    pub keep_bonus: u8,
    /// 中栏卡片显示重要度配色（前端消费）。
    #[serde(default = "default_ai_triage_true")]
    pub show_importance_on_cards: bool,
    /// 侧栏 Trash/Junk 是否显示未读徽标（前端消费）。
    #[serde(default)]
    pub show_trash_unread_badge: bool,
}

pub(crate) const fn default_ai_triage_true() -> bool {
    true
}

pub(crate) const fn default_ai_triage_scope_days() -> u32 {
    30
}

pub(crate) const fn default_ai_triage_concurrency() -> u32 {
    2
}

pub(crate) const fn default_ai_triage_keep_bonus() -> u8 {
    1
}

impl Default for AiTriageConfig {
    fn default() -> Self {
        Self {
            auto_download_enabled: true,
            auto_summary_enabled: true,
            scope_days: default_ai_triage_scope_days(),
            body_concurrency: default_ai_triage_concurrency(),
            llm_concurrency: default_ai_triage_concurrency(),
            cleanup_threshold: 0,
            keep_bonus: default_ai_triage_keep_bonus(),
            show_importance_on_cards: true,
            show_trash_unread_badge: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ai_triage_config_defaults() {
        let config = AiTriageConfig::default();
        assert!(config.auto_download_enabled);
        assert!(config.auto_summary_enabled);
        assert_eq!(config.scope_days, 30);
        assert_eq!(config.body_concurrency, 2);
        assert_eq!(config.llm_concurrency, 2);
        assert_eq!(config.cleanup_threshold, 0);
        assert_eq!(config.keep_bonus, 1);
        assert!(config.show_importance_on_cards);
        assert!(!config.show_trash_unread_badge);
    }

    #[test]
    fn ai_triage_config_deserializes_missing_fields() {
        let config: AiTriageConfig = serde_json::from_str("{}").expect("empty object deserializes");
        assert_eq!(config, AiTriageConfig::default());

        let partial: AiTriageConfig =
            serde_json::from_str(r#"{"auto_download_enabled": false, "scope_days": 7}"#)
                .expect("partial object deserializes");
        assert!(!partial.auto_download_enabled);
        assert_eq!(partial.scope_days, 7);
        assert_eq!(partial.keep_bonus, 1);
        assert!(partial.auto_summary_enabled);
    }

    #[test]
    fn app_config_missing_ai_triage_uses_default() {
        let mut value = serde_json::to_value(AppConfig::default()).expect("serializes");
        value.as_object_mut().expect("object").remove("ai_triage");
        let config: AppConfig = serde_json::from_value(value).expect("missing field deserializes");
        assert_eq!(config.ai_triage, AiTriageConfig::default());
    }
}
