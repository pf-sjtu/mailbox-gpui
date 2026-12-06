//! 全局应用配置命令。
//!
//! 此模块只管理 `settings.json` 中的全局同步与系统通知偏好；账户/文件夹通知
//! 与免打扰仍由 `SQLite` 领域命令管理。

#[allow(clippy::wildcard_imports)]
use crate::*;
use mailbox_core::{NotificationSettings, SyncPreferences};

/// 同步偏好设置请求参数。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncPreferencesSetRequestDto {
    /// 偏好。
    pub preference: SyncPreferences,
    /// 是否迁移仅。
    #[serde(default)]
    pub migrate_only: bool,
}

/// 通知设置设置请求参数。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationSettingsSetRequestDto {
    /// 偏好。
    pub preference: NotificationSettings,
    /// 是否迁移仅。
    #[serde(default)]
    pub migrate_only: bool,
}

/// 配置接口结果，错误含可重试标志。
pub type ConfigCommandResult<T> = Result<T, AppCommandErrorDto>;

/// 可重新下载缓存的独立配额；更新时不覆盖留存与其他维护策略。
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageCacheConfigDto {
    /// 正文缓存最大字节。
    pub body_cache_max_bytes: u64,
}

/// 读取存储缓存配置。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回结构化业务错误。
pub fn storage_cache_config_get() -> ConfigCommandResult<StorageCacheConfigDto> {
    require_app_unlocked().map_err(app_locked_error)?;
    let config = AppConfig::load_default().map_err(AppCommandErrorDto::from_app_error)?;
    Ok(StorageCacheConfigDto {
        body_cache_max_bytes: config.storage.body_cache_max_bytes,
    })
}

/// 设置存储缓存配置。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回结构化业务错误。
pub fn storage_cache_config_set(
    request: StorageCacheConfigDto,
) -> ConfigCommandResult<StorageCacheConfigDto> {
    require_app_unlocked().map_err(app_locked_error)?;
    let paths = AppPaths::default_paths().map_err(AppCommandErrorDto::from_app_error)?;
    AppConfig::update_at_paths(&paths, |config| {
        config.storage.body_cache_max_bytes = request.body_cache_max_bytes;
    })
    .map_err(AppCommandErrorDto::from_app_error)?;
    crate::maintenance::wake_maintenance();
    Ok(request)
}

/// 读取同步偏好。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回结构化业务错误。
pub fn sync_preferences_get() -> ConfigCommandResult<SyncPreferences> {
    let config = AppConfig::load_default().map_err(AppCommandErrorDto::from_app_error)?;
    Ok(config.sync.unwrap_or_default())
}

/// 设置同步偏好。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回结构化业务错误。
pub fn sync_preferences_set(
    request: SyncPreferencesSetRequestDto,
) -> ConfigCommandResult<SyncPreferences> {
    require_app_unlocked().map_err(app_locked_error)?;
    let paths = AppPaths::default_paths().map_err(AppCommandErrorDto::from_app_error)?;
    sync_preferences_set_at(&paths, request)
}

pub(crate) fn sync_preferences_set_at(
    paths: &AppPaths,
    request: SyncPreferencesSetRequestDto,
) -> ConfigCommandResult<SyncPreferences> {
    let preference = normalize_sync_preferences(request.preference);
    let config = AppConfig::update_at_paths(paths, |config| {
        if !(request.migrate_only && config.sync.is_some()) {
            config.sync = Some(preference.clone());
        }
    })
    .map_err(AppCommandErrorDto::from_app_error)?;
    let effective = config.sync.unwrap_or_default();
    if !effective.auto_sync_enabled {
        // 生效配置关闭自动同步：即时取消全部 Inbox IDLE 长连接（退避/等待可中断）。
        crate::runtime::idle::stop_all();
    }
    crate::runtime::wake_periodic_loop();
    Ok(effective)
}

/// 读取通知设置。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回结构化业务错误。
pub fn notification_settings_get() -> ConfigCommandResult<NotificationSettings> {
    let config = AppConfig::load_default().map_err(AppCommandErrorDto::from_app_error)?;
    Ok(config.notifications.unwrap_or_default())
}

/// 设置通知设置。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回结构化业务错误。
pub fn notification_settings_set(
    request: NotificationSettingsSetRequestDto,
) -> ConfigCommandResult<NotificationSettings> {
    require_app_unlocked().map_err(app_locked_error)?;
    let paths = AppPaths::default_paths().map_err(AppCommandErrorDto::from_app_error)?;
    let preference = request.preference;
    let config = AppConfig::update_at_paths(&paths, |config| {
        if !(request.migrate_only && config.notifications.is_some()) {
            config.notifications = Some(preference.clone());
        }
    })
    .map_err(AppCommandErrorDto::from_app_error)?;
    Ok(config.notifications.unwrap_or_default())
}

fn normalize_sync_preferences(mut preference: SyncPreferences) -> SyncPreferences {
    preference.version = 1;
    preference.poll_interval_minutes = preference.poll_interval_minutes.max(1);
    preference.default_lookback_days = preference.default_lookback_days.max(1);
    preference
}

fn app_locked_error(message: String) -> AppCommandErrorDto {
    AppCommandErrorDto::from_app_error(AppError::Auth {
        code: "APP_LOCKED".to_owned(),
        message,
        retryable: false,
    })
}
