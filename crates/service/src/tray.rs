//! 主窗口生命周期与开机启动。

use crate::platform::{AppEvent, AppHost};
use mailbox_core::AppError;
use serde::{Deserialize, Serialize};
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::Duration;

#[cfg(windows)]
mod autostart;

const HIDDEN_WINDOW_IDLE_TIMEOUT: Duration = Duration::from_mins(5);
static HOST: OnceLock<AppHost> = OnceLock::new();
static HIDE_GEN: AtomicU64 = AtomicU64::new(0);
static EDITOR_PROTECTED: AtomicBool = AtomicBool::new(false);

pub(crate) fn register_host(host: AppHost) {
    let _ = HOST.set(host);
}

/// 判断本次托盘启动是否可延迟创建主窗口。
#[must_use]
pub fn should_defer_initial_webview() -> bool {
    let args: Vec<_> = std::env::args_os()
        .skip(1)
        .filter_map(|arg| arg.into_string().ok())
        .collect();
    let browser_args = std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").ok();
    should_defer_initial_webview_from(&args, browser_args.as_deref())
}

/// 根据启动参数判断是否延迟创建主窗口，保留原诊断启动条件。
#[must_use]
pub fn should_defer_initial_webview_from(args: &[String], browser_args: Option<&str>) -> bool {
    let tray_only = args.iter().any(|arg| arg == "--tray-only");
    let observe_runtime = args.iter().any(|arg| arg == "--observe-runtime");
    let remote_debugging = browser_args.is_some_and(|val| val.contains("--remote-debugging-port"));
    tray_only && !observe_runtime && !remote_debugging
}

/// 隐藏主窗口，并安排空闲期间的工作区回收检查。
pub fn hide_main_window(host: &AppHost) {
    host.callbacks().hide_main_window();
    schedule_hidden_window_gc(host);
}

fn schedule_hidden_window_gc(host: &AppHost) {
    let generation = HIDE_GEN.fetch_add(1, Ordering::AcqRel) + 1;
    let host = host.clone();
    crate::platform::spawn(async move {
        tokio::time::sleep(HIDDEN_WINDOW_IDLE_TIMEOUT).await;
        request_hidden_main_window_recycle(&host, generation);
    });
}

fn request_hidden_main_window_recycle(host: &AppHost, generation: u64) {
    if HIDE_GEN.load(Ordering::Acquire) == generation && !host.callbacks().is_main_window_visible()
    {
        host.emit(AppEvent::WorkspaceRecycleRequested(generation));
    }
}

fn hidden_window_can_be_destroyed(visible: bool, protected: bool, confirmed: bool) -> bool {
    !visible && !protected && confirmed
}

/// 供桌面宿主在 UI 线程执行回收前复核可见性、编辑保护和请求代次。
#[must_use]
pub fn hidden_main_window_can_be_destroyed(visible: bool, generation: u64) -> bool {
    hidden_window_can_be_destroyed(
        visible,
        EDITOR_PROTECTED.load(Ordering::Acquire),
        HIDE_GEN.load(Ordering::Acquire) == generation,
    )
}

/// 记录主工作区是否有待保全的编辑，并确认相同代次的隐藏窗口回收请求。
///
/// 回收操作由桌面宿主在 UI 线程执行。
///
/// # Errors
///
/// 保留统一的工作区命令结果，回收确认代次过期时直接返回成功。
pub fn workspace_lifecycle_set(
    protected: bool,
    recycle_generation: Option<u64>,
) -> mailbox_core::AppResult<()> {
    if recycle_generation.is_some_and(|generation| HIDE_GEN.load(Ordering::Acquire) != generation) {
        return Ok(());
    }
    let was_protected = EDITOR_PROTECTED.swap(protected, Ordering::AcqRel);
    if let Some(host) = HOST.get() {
        let visible = host.callbacks().is_main_window_visible();
        if let Some(generation) = recycle_generation {
            if hidden_main_window_can_be_destroyed(visible, generation) {
                host.callbacks().destroy_hidden_main_window(generation);
            }
        } else if was_protected && !protected && !visible {
            schedule_hidden_window_gc(host);
        }
    }
    Ok(())
}

pub(crate) fn on_app_locked_if_initialized() {
    crate::agent_api::on_lock();
    if let Some(host) = HOST.get() {
        host.emit(AppEvent::SystemAppLocked);
        request_hidden_main_window_recycle(host, HIDE_GEN.load(Ordering::Acquire));
    }
}

/// 请求主窗口显示或按需重建，供单实例唤醒或通知激活使用。
pub fn request_wakeup_main_window() {
    if let Some(host) = HOST.get() {
        show_or_recreate_main_window(host);
    }
}

/// 显示主窗口并取消旧代次的回收请求。
pub fn show_or_recreate_main_window(host: &AppHost) {
    HIDE_GEN.fetch_add(1, Ordering::AcqRel);
    host.callbacks().show_or_recreate_main_window();
}

/// `autostart``set`请求参数。
#[derive(Debug, Deserialize)]
pub struct AutostartSetRequestDto {
    /// 是否启用。
    pub enabled: bool,
}

/// `autostart``entry`数据。
#[derive(Debug, Serialize)]
pub struct AutostartEntryDto {
    /// 名称。
    pub name: String,
    /// 来源。
    pub source: &'static str,
    /// 路径。
    pub path: Option<String>,
    /// 是否当前。
    pub current: bool,
    /// 是否应用自有。
    pub owned: bool,
    /// 是否已允许。
    pub allowed: Option<bool>,
}

/// `autostart`状态。
#[derive(Debug, Serialize)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "开机启动、可启用、可修复和盘点完整性是独立 IPC 状态"
)]
pub struct AutostartStatusDto {
    /// 是否启用。
    pub enabled: bool,
    /// 是否可以启用。
    pub can_enable: bool,
    /// 是否修复可用。
    pub repair_available: bool,
    /// 是否待办扫描未完整。
    pub task_scan_incomplete: bool,
    /// 条目。
    pub entries: Vec<AutostartEntryDto>,
}

fn autostart_failure(reason: impl std::fmt::Display) -> AppError {
    AppError::Internal {
        code: "AUTOSTART_SYSTEM".into(),
        message: format!("无法读取或更新系统开机启动设置：{reason}"),
        retryable: true,
    }
}

/// 读取当前版本的启动状态及 Windows 启动项。
///
/// # Errors
///
/// 系统登记读取失败或平台不支持时返回系统错误。
#[cfg_attr(not(windows), allow(clippy::unused_async))]
pub async fn autostart_status() -> Result<AutostartStatusDto, AppError> {
    #[cfg(windows)]
    {
        crate::platform::spawn_blocking(autostart::status)
            .await
            .map_err(autostart_failure)?
    }
    #[cfg(not(windows))]
    {
        Err(autostart_failure("当前系统不支持开机启动管理"))
    }
}

/// 读取开机启动是否已启用。
///
/// # Errors
///
/// 查询系统登记项失败时返回系统错误。
pub async fn autostart_get() -> Result<bool, AppError> {
    autostart_status().await.map(|status| status.enabled)
}

/// 设置开机启动开关，返回设置后的实际状态。
///
/// # Errors
///
/// 启用、停用或状态回读失败时返回系统错误。
#[cfg_attr(not(windows), allow(clippy::unused_async))]
pub async fn autostart_set(request: AutostartSetRequestDto) -> Result<bool, AppError> {
    #[cfg(windows)]
    {
        crate::platform::spawn_blocking(move || autostart::set(request.enabled))
            .await
            .map_err(autostart_failure)?
    }
    #[cfg(not(windows))]
    {
        let _ = request;
        Err(autostart_failure("当前系统不支持开机启动管理"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_gc_preserves_unsaved_editor_and_lock_clears_hidden_window() {
        assert!(!hidden_window_can_be_destroyed(true, false, true));
        assert!(!hidden_window_can_be_destroyed(false, true, true));
        assert!(!hidden_window_can_be_destroyed(false, false, false));
        assert!(hidden_window_can_be_destroyed(false, false, true));
    }

    #[test]
    fn tray_only_defers_webview_except_observe_or_remote_debugging() {
        let tray_only = vec!["--tray-only".to_owned()];
        assert!(should_defer_initial_webview_from(&tray_only, None));
        assert!(!should_defer_initial_webview_from(&[], None));
        assert!(!should_defer_initial_webview_from(
            &["--tray-only".to_owned(), "--observe-runtime".to_owned()],
            None
        ));
        assert!(!should_defer_initial_webview_from(
            &tray_only,
            Some("--remote-debugging-port=9223")
        ));
    }
}
