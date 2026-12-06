use super::*;

/// 全局同步偏好（非敏感）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyncPreferences {
    /// 配置结构版本，用于后续兼容迁移。
    #[serde(default = "default_preferences_version")]
    pub version: u32,
    /// 是否后台自动同步。
    #[serde(default = "default_true")]
    pub auto_sync_enabled: bool,
    /// 轮询分钟数；当前迁移值为 1。
    #[serde(default = "default_poll_interval_minutes")]
    pub poll_interval_minutes: u32,
    /// 是否只同步订阅文件夹。
    #[serde(default)]
    pub sync_subscribed_only: bool,
    /// 新账户默认回溯天数。
    #[serde(default = "default_lookback_days")]
    pub default_lookback_days: u32,
}

pub(crate) const fn default_preferences_version() -> u32 {
    1
}

pub(crate) const fn default_poll_interval_minutes() -> u32 {
    1
}

pub(crate) const fn default_lookback_days() -> u32 {
    30
}

impl Default for SyncPreferences {
    fn default() -> Self {
        Self {
            version: default_preferences_version(),
            auto_sync_enabled: true,
            poll_interval_minutes: default_poll_interval_minutes(),
            sync_subscribed_only: false,
            default_lookback_days: default_lookback_days(),
        }
    }
}

/// 应用级系统通知开关（不覆盖 `SQLite` 中的账户/文件夹偏好或 DND）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NotificationSettings {
    /// 是否允许系统通知。
    #[serde(default = "default_true")]
    pub system_enabled: bool,
    /// 是否播放通知声音。
    #[serde(default = "default_true")]
    pub sound_enabled: bool,
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self {
            system_enabled: true,
            sound_enabled: true,
        }
    }
}

/// 邮件退订扫描偏好（非敏感）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct UnsubscribeConfig {
    /// 排除关键词：命中则不进入候选、不送 LLM（主题/发件人/域名/正文）。
    #[serde(default)]
    pub exclude_keywords: Vec<String>,
}

/// 本地磁盘与维护策略（非敏感）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoragePolicyConfig {
    /// 可重新下载的完整正文缓存配额；默认 2 GiB，0 关闭自动逐出。
    #[serde(default = "default_body_cache_max_bytes")]
    pub body_cache_max_bytes: u64,
    /// Junk 保留天数；默认 30。
    #[serde(default = "default_junk_retention_days")]
    pub junk_retention_days: u32,
    /// Trash 保留天数；`0` 表示不自动清理。默认 0。
    #[serde(default)]
    pub trash_retention_days: u32,
    /// 是否启用 blobs 目录 orphan GC。默认 true。
    #[serde(default = "default_true")]
    pub orphan_gc_enabled: bool,
    /// 脱敏实体字典 GC 天数：删除无 `message_deid` 引用且超过该天数未使用的实体。
    /// `None` 表示关闭（默认；Adhoc 提示词实体无引用，保守关闭）。
    #[serde(default)]
    pub deid_entity_gc_days: Option<u32>,
}

pub(crate) const fn default_junk_retention_days() -> u32 {
    30
}

pub(crate) const fn default_body_cache_max_bytes() -> u64 {
    2 * 1024 * 1024 * 1024
}

pub(crate) const fn default_true() -> bool {
    true
}

impl Default for StoragePolicyConfig {
    fn default() -> Self {
        Self {
            body_cache_max_bytes: default_body_cache_max_bytes(),
            junk_retention_days: default_junk_retention_days(),
            trash_retention_days: 0,
            orphan_gc_enabled: true,
            deid_entity_gc_days: None,
        }
    }
}

/// 前端 `LayoutPreference` 镜像。字段名小写下划线 + serde 重命名兼容前端 camelCase。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LayoutPreferenceDto {
    /// 侧边栏是否折叠。
    #[serde(default)]
    pub sidebar_collapsed: bool,
    /// 邮件列表栏是否折叠。
    #[serde(default)]
    pub list_collapsed: bool,
    /// 阅读器栏是否折叠(与 list 不能同时为 true,由前端 `normalizeLayoutPreference` 保证)。
    #[serde(default)]
    pub reader_collapsed: bool,
    /// 移动端导航模式:"tabs" 顶部标签 / "drawer" 侧拉抽屉。
    #[serde(default = "default_layout_mobile_navigation")]
    pub mobile_navigation: String,
}

pub(crate) fn default_layout_mobile_navigation() -> String {
    "tabs".to_owned()
}

/// 前端 `ThemePreference` 镜像。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ThemePreferenceDto {
    /// 配色方案：`sand_graphite` 或 `anthropic`。
    pub palette: String,
    /// 明暗模式：`system` / `light` / `dark`。
    pub mode: String,
}
