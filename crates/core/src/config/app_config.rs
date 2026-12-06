use super::*;

#[test]
fn agent_interface_defaults_to_disabled_for_existing_profiles() {
    let mut persisted = serde_json::to_value(AppConfig::default()).unwrap();
    persisted.as_object_mut().unwrap().remove("agent_api");
    let loaded: AppConfig = serde_json::from_value(persisted).unwrap();
    assert_eq!(
        serde_json::to_value(loaded).unwrap()["agent_api"]["enabled"],
        false
    );
}

/// 应用配置。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppConfig {
    /// 文件级乐观并发版本；CAS 写入用它拒绝陈旧客户端覆盖。
    #[serde(default)]
    pub revision: u64,
    /// AI / LLM 配置。
    pub llm: LlmConfig,
    /// 本地脱敏服务配置。Bearer token 入 keyring，不写入配置文件。
    #[serde(default)]
    pub deid: DeidConfig,
    /// `OAuth2` 客户端配置。
    pub oauth: OAuthConfig,
    /// 临时邮箱配置。
    pub temp_mail: TempMailConfig,
    /// 本地数据库加密配置；主口令只进 keyring。
    #[serde(default)]
    pub database_encryption: DatabaseEncryptionConfig,
    /// 应用独立口令与自动锁定配置；口令只进 keyring。
    #[serde(default)]
    pub app_lock: AppLockConfig,
    /// 本机 Agent 接口与技能目录偏好。
    #[serde(default)]
    pub agent_api: AgentApiConfig,
    /// 可选全局默认代理。账户级配置优先。
    pub default_proxy: Option<String>,
    /// 账号使用策略。key 为邮箱地址，敏感凭据仍不写入配置。
    #[serde(default)]
    pub account_policies: HashMap<String, AccountPolicy>,
    /// 前端布局偏好(sidebar/list/reader 折叠 + 移动端导航模式),老 settings.json 没
    /// 该字段时 `#[serde(default)]` 让读取不报错。
    #[serde(default)]
    pub layout: Option<LayoutPreferenceDto>,
    /// 前端主题偏好(配色方案 + 明暗模式)。旧配置没有该字段时使用前端默认值。
    #[serde(default)]
    pub theme: Option<ThemePreferenceDto>,
    /// 最近一次写入 `settings.json` 的 Unix 秒（UTC）。展示由前端按北京时间格式化。
    #[serde(default)]
    pub updated_at_epoch_secs: Option<i64>,
    /// 本地存储/磁盘维护策略。
    #[serde(default)]
    pub storage: StoragePolicyConfig,
    /// 邮件退订助手偏好。
    #[serde(default)]
    pub unsubscribe: UnsubscribeConfig,
    /// 同步全局偏好。`None` 表示旧配置尚未迁移。
    #[serde(default)]
    pub sync: Option<SyncPreferences>,
    /// 全局系统通知偏好；账户/文件夹通知与 DND 仍保留在 `SQLite`。
    #[serde(default)]
    pub notifications: Option<NotificationSettings>,
    /// AI 自动分级流水线配置。
    #[serde(default)]
    pub ai_triage: AiTriageConfig,
    /// Jev（System One）先验重要度分级配置。API key 入 keyring。
    #[serde(default)]
    pub jev: JevConfig,
}

/// 账号在开发、测试与只读导入场景中的使用策略。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "配置文件需要显式读写权限标志"
)]
pub struct AccountPolicy {
    /// 兼容旧配置：是否允许被自动化测试选择。
    #[serde(default)]
    pub allow_automated_tests: bool,
    /// 是否允许自动化只读测试选择。
    #[serde(default)]
    pub allow_read_tests: bool,
    /// 是否允许自动化写操作测试选择。
    #[serde(default)]
    pub allow_write_tests: bool,
    /// 是否允许自动化自发自收测试选择。
    #[serde(default)]
    pub allow_self_send_tests: bool,
    /// 是否只能执行只读操作。
    #[serde(default)]
    pub read_only: bool,
    /// 是否是临时邮箱账号。
    #[serde(default)]
    pub temporary: bool,
    /// 是否跳过凭据录入。
    #[serde(default)]
    pub skip_credentials: bool,
    /// 人类可读备注，禁止放敏感信息。
    pub note: Option<String>,
}

/// 外接 LLM 配置。API key 入 keyring，不写入配置文件。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LlmConfig {
    /// `OpenAI` 兼容 base URL。
    pub base_url: Option<String>,
    /// 模型名。
    pub model: Option<String>,
    /// 最大输出 token。
    pub max_tokens: u32,
    /// 温度，保留字符串避免浮点序列化差异。
    pub temperature: String,
    /// 请求超时秒数。
    pub timeout_secs: u64,
    /// 单封总结输入字符上限。
    pub summarize_max_input_chars: usize,
    /// AI 隐私总开关。
    pub enabled: bool,
    /// 是否已确认首次 AI 外发告知。
    #[serde(default)]
    pub privacy_notice_acknowledged: bool,
}

/// `OAuth2` 配置。client secret 入 keyring，不写入配置文件。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OAuthConfig {
    /// Google OAuth client id。
    pub google_client_id: Option<String>,
    /// Microsoft OAuth client id。
    pub microsoft_client_id: Option<String>,
}

/// `cloudflare_temp_email` 配置。Admin password 入 keyring，不写入配置文件。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TempMailConfig {
    /// 手动浏览全局管理收件箱；不自动同步、通知或存档。
    #[serde(default)]
    pub global_inbox_enabled: bool,
    /// Worker API 域名。
    pub worker_domain: Option<String>,
    /// 邮箱域名。
    pub email_domain: Option<String>,
    /// 轮询间隔秒数。
    pub poll_interval_secs: u64,
    /// 发送前用 Admin 自动开通/补齐 `address_sender` 发信额度（默认开）。
    #[serde(default = "default_temp_mail_auto_grant_send")]
    pub auto_grant_send: bool,
    /// 自动授予的最小余额（封）。
    #[serde(default = "default_temp_mail_auto_grant_balance")]
    pub auto_grant_balance: u32,
}

pub(crate) const fn default_temp_mail_auto_grant_send() -> bool {
    true
}

pub(crate) const fn default_temp_mail_auto_grant_balance() -> u32 {
    20
}

/// 本地数据库加密配置。主口令不写入该结构。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct DatabaseEncryptionConfig {
    /// 是否启用本地数据库加密。
    #[serde(default)]
    pub enabled: bool,
}

/// 应用独立口令与自动锁定配置。口令不写入该结构。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppLockConfig {
    /// 是否启用应用锁定。
    #[serde(default)]
    pub enabled: bool,
    /// 自动锁定超时秒数；`None` 或 `Some(0)` 表示不自动锁定。
    #[serde(default)]
    pub auto_lock_timeout_secs: Option<u64>,
    /// 连续失败尝试上限。
    #[serde(default = "default_app_lock_max_failed_attempts")]
    pub max_failed_attempts: u32,
}

impl Default for AppLockConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            auto_lock_timeout_secs: None,
            max_failed_attempts: default_app_lock_max_failed_attempts(),
        }
    }
}

pub(crate) const fn default_app_lock_max_failed_attempts() -> u32 {
    5
}

/// Agent 接口持久偏好，访问令牌独立于设置文件。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct AgentApiConfig {
    /// 是否启动本机回环接口。
    #[serde(default)]
    pub enabled: bool,
    /// 用户额外配置的全局技能目录。
    #[serde(default)]
    pub skill_dirs: Vec<std::path::PathBuf>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            revision: 0,
            llm: LlmConfig {
                base_url: None,
                model: None,
                max_tokens: 512,
                temperature: "0.3".to_owned(),
                timeout_secs: 30,
                summarize_max_input_chars: 6_000,
                enabled: false,
                privacy_notice_acknowledged: false,
            },
            deid: DeidConfig::default(),
            oauth: OAuthConfig {
                google_client_id: None,
                microsoft_client_id: None,
            },
            temp_mail: TempMailConfig {
                global_inbox_enabled: false,
                worker_domain: None,
                email_domain: None,
                poll_interval_secs: 10,
                auto_grant_send: true,
                auto_grant_balance: 20,
            },
            database_encryption: DatabaseEncryptionConfig::default(),
            app_lock: AppLockConfig::default(),
            agent_api: AgentApiConfig::default(),
            default_proxy: None,
            account_policies: HashMap::new(),
            layout: None,
            theme: None,
            updated_at_epoch_secs: None,
            storage: StoragePolicyConfig::default(),
            unsubscribe: UnsubscribeConfig::default(),
            sync: None,
            notifications: None,
            ai_triage: AiTriageConfig::default(),
            jev: JevConfig::default(),
        }
    }
}

impl AppConfig {
    /// 从默认 `~/.config/mailbox/settings.json` 加载配置。
    ///
    /// # Errors
    ///
    /// 当默认路径解析、目录创建或 JSON 读取失败时返回错误。
    pub fn load_default() -> AppResult<Self> {
        let paths = AppPaths::default_paths()?;
        Self::load_from_paths(&paths)
    }

    /// 从指定目录的 `settings.json` 加载配置；文件不存在时返回默认值并创建文件。
    ///
    /// # Errors
    ///
    /// 当目录创建、文件读取、JSON 解析或默认配置写入失败时返回错误。
    pub fn load_from_dir(config_dir: impl AsRef<Path>) -> AppResult<Self> {
        Self::load_from_paths(&AppPaths::from_config_dir(config_dir))
    }

    /// 从路径集合加载配置。
    ///
    /// # Errors
    ///
    /// 当目录创建、文件读取、JSON 解析或默认配置写入失败时返回错误。
    pub fn load_from_paths(paths: &AppPaths) -> AppResult<Self> {
        paths.ensure_config_dir()?;
        let settings_file = paths.settings_file();
        if !settings_file.exists() {
            let config = Self::default();
            config.save_to_paths(paths)?;
            return Ok(config);
        }
        let text = fs::read_to_string(settings_file).map_err(|error| config_io_error(&error))?;
        serde_json::from_str(&text).map_err(|error| AppError::Validation {
            code: "SETTINGS_JSON_INVALID".to_owned(),
            message: error.to_string(),
        })
    }

    /// 保存到指定目录的 `settings.json`。
    ///
    /// # Errors
    ///
    /// 当目录创建、JSON 序列化或文件写入失败时返回错误。
    pub fn save_to_dir(&self, config_dir: impl AsRef<Path>) -> AppResult<()> {
        self.save_to_paths(&AppPaths::from_config_dir(config_dir))
    }

    /// 保存到路径集合的 settings 文件。
    ///
    /// 每次成功写入会刷新 `updated_at_epoch_secs` 为当前 UTC 秒。
    ///
    /// # Errors
    ///
    /// 当目录创建、JSON 序列化或文件写入失败时返回错误。
    pub fn save_to_paths(&self, paths: &AppPaths) -> AppResult<()> {
        let mut stamped = self.clone();
        stamped.updated_at_epoch_secs = Some(current_epoch_secs());
        save_stamped_to_paths(&stamped, paths)
    }

    /// 在进程内串行执行一次完整的读-改-写，避免多个设置入口互相覆盖字段。
    ///
    /// 损坏 JSON 会返回 `SETTINGS_JSON_INVALID`，绝不以默认值覆盖原文件。
    /// 可选偏好字段保持 `None`，由各自的显式迁移命令决定是否创建。
    ///
    /// # Errors
    ///
    /// 当锁中毒、配置读取、序列化或原子替换失败时返回错误，原 settings 文件保留。
    pub fn update_at_paths(paths: &AppPaths, update: impl FnOnce(&mut Self)) -> AppResult<Self> {
        Self::update_at_paths_inner(paths, None, update)
    }

    /// 在指定的文件版本仍为当前值时执行一次原子 read-modify-write。
    ///
    /// 调用方应从前一次读取的 `revision` 传入期望值；若另一写入已提交则返回
    /// `CONFIG_REVISION_CONFLICT`，不会覆盖新字段。
    ///
    /// # Errors
    ///
    /// 当版本已变化或配置读写失败时返回错误。
    pub fn update_at_paths_if_revision(
        paths: &AppPaths,
        expected_revision: u64,
        update: impl FnOnce(&mut Self),
    ) -> AppResult<Self> {
        Self::update_at_paths_inner(paths, Some(expected_revision), update)
    }

    pub(crate) fn update_at_paths_inner(
        paths: &AppPaths,
        expected_revision: Option<u64>,
        update: impl FnOnce(&mut Self),
    ) -> AppResult<Self> {
        let _guard = CONFIG_UPDATE_LOCK
            .get_or_init(|| Mutex::new(()))
            .lock()
            .map_err(|_| AppError::Internal {
                code: "CONFIG_UPDATE_LOCK_POISONED".to_owned(),
                message: "settings update lock is poisoned".to_owned(),
                retryable: true,
            })?;
        let mut config = Self::load_from_paths(paths)?;
        if let Some(expected_revision) = expected_revision
            && config.revision != expected_revision
        {
            return Err(AppError::validation(
                "CONFIG_REVISION_CONFLICT",
                format!(
                    "settings revision changed: expected {expected_revision}, current {}",
                    config.revision
                ),
            ));
        }
        update(&mut config);
        config.revision = config.revision.saturating_add(1);
        config.updated_at_epoch_secs = Some(current_epoch_secs());
        save_stamped_to_paths(&config, paths)?;
        Ok(config)
    }
}
