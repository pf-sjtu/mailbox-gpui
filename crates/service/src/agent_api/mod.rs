//! 仅向本机回环提供 Mailbox Agent 接口。
mod confirm;
mod methods;
pub mod skills;
mod transport;

use crate::platform::AppHost;
use mailbox_core::{AppConfig, AppPaths};
use serde::Serialize;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Mutex, MutexGuard, OnceLock},
};
use uuid::Uuid;

pub use confirm::{ConfirmationDecision, ConfirmationSummary, PendingConfirmation};
pub use transport::Listener;

#[derive(Clone, Copy, Debug, Serialize)]
struct ApiError {
    code: &'static str,
    message: &'static str,
}

impl ApiError {
    const fn new(code: &'static str, message: &'static str) -> Self {
        Self { code, message }
    }

    const fn invalid() -> Self {
        Self::new("INVALID_PARAMS", "Invalid or missing method parameters.")
    }

    const fn locked() -> Self {
        Self::new("APP_LOCKED", "Unlock Mailbox before accessing mail.")
    }

    const fn unavailable() -> Self {
        Self::new(
            "UNAVAILABLE",
            "Enable the local interface in Mailbox settings.",
        )
    }

    fn service(reason: &str) -> Self {
        if reason.contains("APP_LOCKED") {
            Self::locked()
        } else if reason.contains("ATTACHMENT_PATH_EXISTS") {
            Self::new(
                "ATTACHMENT_PATH_EXISTS",
                "Destination already exists. Choose a new path.",
            )
        } else if reason.contains("ATTACHMENT_UNAVAILABLE") {
            Self::new(
                "ATTACHMENT_UNAVAILABLE",
                "Mailbox could not retrieve the available attachment data.",
            )
        } else if reason.contains("DRAFT_CHANGED") || reason.contains("COMPOSE_DRAFT_CONFLICT") {
            Self::new(
                "DRAFT_CHANGED",
                "The source draft changed after the request.",
            )
        } else if reason.contains("ACCOUNT_CHANGED") {
            Self::new(
                "ACCOUNT_CHANGED",
                "The account changed after the confirmation was prepared.",
            )
        } else if reason.contains("COMPOSE_OUTCOME_UNKNOWN") || reason.contains("SMTP_SEND_UNKNOWN")
        {
            Self::new(
                "SEND_OUTCOME_UNKNOWN",
                "Check the Mailbox send receipt before trying again.",
            )
        } else if reason.contains("READ_ONLY") || reason.contains("read-only") {
            Self::new("READ_ONLY", "The account does not permit this operation.")
        } else {
            Self::new("MAILBOX_ERROR", "Mailbox could not complete the operation.")
        }
    }
}

type Reply = Result<serde_json::Value, ApiError>;

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// 最近一次 API 调用的无正文审计记录。
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
    /// 完成时间。
    pub time: chrono::DateTime<chrono::Utc>,
    /// 已注册的方法，未知方法以固定名称记录。
    pub method: &'static str,
    /// 方法是否成功。
    pub ok: bool,
    /// 稳定错误码。
    pub error_code: Option<&'static str>,
}

#[derive(Default)]
struct Desktop {
    host: Option<AppHost>,
    observe_only: bool,
    listener: Option<Listener>,
    audit: std::sync::Arc<Mutex<VecDeque<AuditEntry>>>,
}

fn desktop() -> &'static Mutex<Desktop> {
    static DESKTOP: OnceLock<Mutex<Desktop>> = OnceLock::new();
    DESKTOP.get_or_init(Mutex::default)
}

pub(crate) fn initialize(host: AppHost, observe_only: bool) {
    let mut desktop = lock(desktop());
    desktop.host = Some(host);
    desktop.observe_only = observe_only;
    let Ok(paths) = AppPaths::default_paths() else {
        return;
    };
    let _ = std::fs::remove_file(transport::endpoint_path(&paths));
    if AppConfig::load_from_paths(&paths).is_ok_and(|config| config.agent_api.enabled) {
        let _ = desktop.start(paths);
    }
}

impl Desktop {
    fn start(&mut self, paths: AppPaths) -> Result<(), String> {
        if self.listener.is_none() {
            let host = self
                .host
                .clone()
                .ok_or_else(|| "AGENT_HOST_UNAVAILABLE".to_owned())?;
            self.listener = Some(
                Listener::start_with_audit(paths, host, self.observe_only, self.audit.clone())
                    .map_err(|error| error.to_string())?,
            );
        }
        Ok(())
    }
}

pub(crate) fn shutdown() {
    lock(desktop()).listener = None;
}

pub(crate) fn on_lock() {
    if let Some(listener) = lock(desktop()).listener.as_ref() {
        listener.cancel_pending(ApiError::locked());
    }
}

/// 当前启用状态与监听端口。
#[must_use]
pub fn status() -> (bool, Option<u16>) {
    let port = lock(desktop()).listener.as_ref().map(Listener::port);
    let enabled = AppConfig::load_default().is_ok_and(|config| config.agent_api.enabled);
    (enabled, port)
}

/// 持久化设置并启动或停止监听。
///
/// # Errors
///
/// 写设置、启动监听或发布端点文件失败时返回错误。
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    crate::require_app_unlocked()?;
    let paths = crate::platform::app_paths()?;
    let mut desktop = lock(desktop());
    let previously_running = desktop.listener.is_some();
    if enabled {
        desktop.start(paths.clone())?;
    }
    if let Err(error) =
        AppConfig::update_at_paths(&paths, |config| config.agent_api.enabled = enabled)
    {
        if !previously_running {
            desktop.listener = None;
        }
        return Err(error.to_string());
    }
    if !enabled {
        desktop.listener = None;
    }
    Ok(())
}

/// 重置活跃监听器的令牌。
///
/// # Errors
///
/// 应用已锁定、未监听或不能更新端点文件时返回错误。
pub fn rotate_token() -> Result<(), String> {
    crate::require_app_unlocked()?;
    lock(desktop())
        .listener
        .as_ref()
        .ok_or_else(|| "AGENT_HOST_UNAVAILABLE".to_owned())?
        .rotate()
        .map_err(|error| error.to_string())
}

/// 返回从最新到最早的调用审计。
#[must_use]
pub fn audit() -> Vec<AuditEntry> {
    lock(&lock(desktop()).audit).iter().rev().cloned().collect()
}

/// 取得最早的待确认项，供窗口重建或事件丢失时重新同步。
#[must_use]
pub fn pending_confirmation() -> Option<PendingConfirmation> {
    lock(desktop()).listener.as_ref()?.pending()
}

/// 从本进程桌面用户界面提交决定。
#[must_use]
pub fn resolve(id: Uuid, decision: ConfirmationDecision) -> bool {
    if crate::require_app_unlocked().is_err() {
        return false;
    }
    lock(desktop())
        .listener
        .as_ref()
        .is_some_and(|listener| listener.resolve(id, decision))
}

/// 返回随当前应用一同交付的 CLI 路径。
#[must_use]
pub fn cli_path() -> PathBuf {
    std::env::current_exe()
        .unwrap_or_default()
        .with_file_name(if cfg!(windows) {
            "mailbox-agent.exe"
        } else {
            "mailbox-agent"
        })
}
