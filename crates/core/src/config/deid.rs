use super::*;

/// 本地脱敏服务（deid-server）配置。Bearer token 入 keyring（app-level nil UUID
/// target `mailbox/<nil-uuid>/deid_token`），不写入配置文件。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeidConfig {
    /// 是否启用 AI 外发脱敏。默认关闭，fail-closed。
    #[serde(default)]
    pub enabled: bool,
    /// 脱敏服务 base URL；只允许回环地址（`127.0.0.1` / `localhost` / `[::1]`）。
    #[serde(default = "default_deid_base_url")]
    pub base_url: String,
    /// 请求超时秒数。
    #[serde(default = "default_deid_timeout_secs")]
    pub timeout_secs: u64,
    /// 检测类别白名单（大写枚举名）；空数组 = 全部类别。
    #[serde(default)]
    pub categories: Vec<String>,
    /// NER 分数阈值；保留字符串避免浮点序列化差异（同 `LlmConfig.temperature`）。
    #[serde(default = "default_deid_min_score")]
    pub min_score: String,
    /// 是否接受 NER 不可用的降级服务（health `npu_active=false`）。默认拒绝。
    #[serde(default)]
    pub allow_degraded: bool,
    /// 托管 deid-server.exe 路径覆盖；缺省依次尝试
    /// `<app_exe>/deid/deid-server.exe` 与 `<app_exe>/deid-server.exe`。
    #[serde(default)]
    pub server_path: Option<String>,
}

pub(crate) fn default_deid_base_url() -> String {
    "http://127.0.0.1:8765".to_owned()
}

pub(crate) const fn default_deid_timeout_secs() -> u64 {
    10
}

pub(crate) fn default_deid_min_score() -> String {
    "0.5".to_owned()
}

impl Default for DeidConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            base_url: default_deid_base_url(),
            timeout_secs: default_deid_timeout_secs(),
            categories: Vec::new(),
            min_score: default_deid_min_score(),
            allow_degraded: false,
            server_path: None,
        }
    }
}

impl DeidConfig {
    /// 解析 `min_score` 字符串为 `f32`；空串表示交给服务端默认值。
    ///
    /// # Errors
    ///
    /// 当字符串不是有限数字时返回 `DEID_MIN_SCORE_INVALID` 校验错误。
    pub fn min_score_parsed(&self) -> AppResult<Option<f32>> {
        let trimmed = self.min_score.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let value: f32 = trimmed.parse().map_err(|_| {
            AppError::validation("DEID_MIN_SCORE_INVALID", "deid min_score must be a number")
        })?;
        if !value.is_finite() {
            return Err(AppError::validation(
                "DEID_MIN_SCORE_INVALID",
                "deid min_score must be finite",
            ));
        }
        Ok(Some(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deid_config_defaults_match_spec() {
        let config = DeidConfig::default();
        assert!(!config.enabled);
        assert_eq!(config.base_url, "http://127.0.0.1:8765");
        assert_eq!(config.timeout_secs, 10);
        assert!(config.categories.is_empty());
        assert_eq!(config.min_score, "0.5");
        assert!(!config.allow_degraded);
        assert_eq!(config.min_score_parsed().expect("parse"), Some(0.5));
    }

    #[test]
    fn min_score_parsed_rejects_garbage() {
        let bad = DeidConfig {
            min_score: "abc".to_owned(),
            ..DeidConfig::default()
        };
        assert!(bad.min_score_parsed().is_err());
        let empty = DeidConfig {
            min_score: String::new(),
            ..DeidConfig::default()
        };
        assert_eq!(empty.min_score_parsed().expect("empty ok"), None);
    }

    #[test]
    fn old_settings_json_without_deid_deserializes_to_defaults() {
        // 旧版 settings.json 没有 deid 字段：序列化默认配置后剔除该键，反序列化应得默认值。
        let mut value = serde_json::to_value(AppConfig::default()).expect("serialize");
        value.as_object_mut().expect("object").remove("deid");
        let config: AppConfig = serde_json::from_value(value).expect("deserialize");
        assert_eq!(config.deid, DeidConfig::default());
    }

    #[test]
    fn old_settings_json_without_deid_entity_gc_days() {
        let mut value = serde_json::to_value(AppConfig::default()).expect("serialize");
        value
            .as_object_mut()
            .and_then(|root| root.get_mut("storage"))
            .and_then(serde_json::Value::as_object_mut)
            .expect("storage object")
            .remove("deid_entity_gc_days");
        let config: AppConfig = serde_json::from_value(value).expect("deserialize");
        assert_eq!(config.storage.deid_entity_gc_days, None);
    }
}
