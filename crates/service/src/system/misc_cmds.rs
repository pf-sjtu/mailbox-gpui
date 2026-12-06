use super::*;

/// 使用系统默认处理程序打开已允许的链接。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
#[allow(clippy::needless_pass_by_value, reason = "保持既有请求参数签名")]
pub fn open_external_url(request: OpenExternalUrlRequestDto) -> Result<(), String> {
    crate::network_policy::require_network_access_str()?;
    let url = request.url.trim();
    if url.is_empty() {
        return Err("url is empty".to_owned());
    }
    // http(s) 外链 + mailto（系统默认邮件客户端 / 协议处理）。
    // 应用内正文 mailto 优先走 compose；本命令作兜底。
    let allowed = url.starts_with("http://")
        || url.starts_with("https://")
        || url.to_ascii_lowercase().starts_with("mailto:");
    if !allowed {
        return Err("only http(s) or mailto urls are allowed".to_owned());
    }
    if url.to_ascii_lowercase().starts_with("mailto:") {
        // 基础校验：拒绝明显非 mailto 或夹带控制字符
        if url.chars().any(char::is_control) {
            return Err("mailto url contains control characters".to_owned());
        }
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: 避免子进程闪出黑色控制台窗。
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // 禁止 `cmd /C start "" <url>`：cmd 会把 query 中的 `&` 当成命令分隔符，
        // OAuth authorize URL 被截断后 Azure 报 AADSTS900144 missing client_id。
        // rundll32 url.dll 按完整 URL 打开，保留全部 query 参数。
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|error| error.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map_err(|error| error.to_string())?;
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// 读取主界面使用的应用配置状态。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回错误字符串。
pub fn get_app_config() -> Result<AppConfigDto, String> {
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    Ok(AppConfigDto {
        ai_enabled: config.llm.enabled,
        llm_model: config.llm.model,
        temp_mail_configured: config.temp_mail.worker_domain.is_some()
            && config.temp_mail.email_domain.is_some(),
        database_encryption_enabled: config.database_encryption.enabled,
    })
}

/// 读取现有布局偏好。
///
/// # Errors
///
/// 读取用户资料目录或读写设置文件失败时返回错误字符串。
pub fn layout_preference_get() -> Result<Option<LayoutPreferenceDto>, String> {
    layout_preference_get_at_paths(&crate::platform::app_paths()?)
}

pub(crate) fn layout_preference_get_at_paths(
    paths: &AppPaths,
) -> Result<Option<LayoutPreferenceDto>, String> {
    let config = AppConfig::load_from_paths(paths).map_err(|error| error.to_string())?;
    Ok(config.layout)
}

/// 校验并保存布局偏好。
///
/// # Errors
///
/// 读取用户资料目录或读写设置文件失败时返回错误字符串。
pub fn layout_preference_set(request: LayoutPreferenceDto) -> Result<LayoutPreferenceDto, String> {
    layout_preference_set_at_paths(&crate::platform::app_paths()?, request)
}

pub(crate) fn layout_preference_set_at_paths(
    paths: &AppPaths,
    request: LayoutPreferenceDto,
) -> Result<LayoutPreferenceDto, String> {
    // 限制 mobile_navigation 取值,避免前端传非法值污染配置。
    let mut next = request;
    if next.mobile_navigation != "drawer" {
        "tabs".clone_into(&mut next.mobile_navigation);
    }
    AppConfig::update_at_paths(paths, |config| {
        config.layout = Some(next.clone());
    })
    .map_err(|error| error.to_string())?;
    Ok(next)
}

/// 读取现有主题偏好。
///
/// # Errors
///
/// 读取用户资料目录或读写设置文件失败时返回错误字符串。
pub fn theme_preference_get() -> Result<Option<ThemePreferenceDto>, String> {
    theme_preference_get_at_paths(&crate::platform::app_paths()?)
}

pub(crate) fn theme_preference_get_at_paths(
    paths: &AppPaths,
) -> Result<Option<ThemePreferenceDto>, String> {
    let config = AppConfig::load_from_paths(paths).map_err(|error| error.to_string())?;
    Ok(config.theme)
}

/// 按受支持的配色与模式保存主题偏好。
///
/// # Errors
///
/// 读取用户资料目录或读写设置文件失败时返回错误字符串。
pub fn theme_preference_set(request: ThemePreferenceDto) -> Result<ThemePreferenceDto, String> {
    theme_preference_set_at_paths(&crate::platform::app_paths()?, request)
}

pub(crate) fn theme_preference_set_at_paths(
    paths: &AppPaths,
    request: ThemePreferenceDto,
) -> Result<ThemePreferenceDto, String> {
    let mut next = request;
    if next.palette != "anthropic" {
        "sand_graphite".clone_into(&mut next.palette);
    }
    if !matches!(next.mode.as_str(), "light" | "dark") {
        "system".clone_into(&mut next.mode);
    }
    AppConfig::update_at_paths(paths, |config| {
        config.theme = Some(next.clone());
    })
    .map_err(|error| error.to_string())?;
    Ok(next)
}

/// 读取 `settings.json` 最近保存时间（Unix 秒，UTC）。
///
/// 优先 `AppConfig.updated_at_epoch_secs`；旧配置无字段时回退文件 mtime。
///
/// # Errors
///
/// 读取用户资料目录或读写设置文件失败时返回错误字符串。
pub fn settings_last_saved_get() -> Result<Option<i64>, String> {
    settings_last_saved_get_at_paths(&crate::platform::app_paths()?)
}

pub(crate) fn settings_last_saved_get_at_paths(paths: &AppPaths) -> Result<Option<i64>, String> {
    let config = AppConfig::load_from_paths(paths).map_err(|error| error.to_string())?;
    if let Some(epoch) = config.updated_at_epoch_secs {
        return Ok(Some(epoch));
    }
    let file = paths.settings_file();
    match std::fs::metadata(&file) {
        Ok(meta) => {
            let modified = meta.modified().map_err(|error| error.to_string())?;
            let secs = modified
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
            Ok(Some(secs))
        }
        Err(_) => Ok(None),
    }
}

/// 轻量刷新 `settings.json` 的 `updated_at_epoch_secs`（不改业务字段）。
///
/// 供 localStorage 偏好、签名等保存成功后统一戳记，驱动设置页「最近保存」展示。
///
/// # Errors
///
/// 读取用户资料目录或读写设置文件失败时返回错误字符串。
pub fn settings_touch() -> Result<i64, String> {
    settings_touch_at_paths(&crate::platform::app_paths()?)
}

pub(crate) fn settings_touch_at_paths(paths: &AppPaths) -> Result<i64, String> {
    let again = AppConfig::update_at_paths(paths, |_| {}).map_err(|error| error.to_string())?;
    Ok(again.updated_at_epoch_secs.unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
    }))
}

pub(crate) fn parse_security(value: Option<&str>) -> Result<Option<SocketSecurity>, String> {
    value
        .map(
            |security| match security.trim().to_ascii_lowercase().as_str() {
                "ssl" => Ok(SocketSecurity::Ssl),
                "starttls" => Ok(SocketSecurity::Starttls),
                other => Err(format!("unsupported socket security: {other}")),
            },
        )
        .transpose()
}
