//! 新邮件通知、免打扰（DND）和过滤偏好的 应用命令与辅助。
//!
//! 从 main.rs 拆出，降低单文件体量；命令经 crate root 重导出。

#[allow(clippy::wildcard_imports)]
use crate::*;
use mailbox_core::AppPaths;
use serde::Deserialize;
pub(crate) mod native;
pub mod open;
use uuid::Uuid;

/// `system`通知显示请求参数。
#[derive(Debug, Deserialize)]
pub struct SystemNotificationShowRequestDto {
    /// 标题。
    pub title: String,
    /// 正文。
    pub body: String,
}

/// 弹出系统级通知（Windows 右下角 Toast）。
///
/// 开发态未安装包时可能显示为 PowerShell/宿主名；正式安装包显示应用名。
/// 免打扰由前端在调用前用 `do_not_disturb_active` 判断。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
#[allow(clippy::needless_pass_by_value, reason = "保持既有请求参数签名")]
pub fn system_notification_show(request: SystemNotificationShowRequestDto) -> Result<(), String> {
    let title = request.title.trim();
    let body = request.body.trim();
    if title.is_empty() && body.is_empty() {
        return Err("notification title and body are empty".to_owned());
    }
    if crate::app_lock_blocks_background_work() {
        return Ok(());
    }
    native::show(
        if title.is_empty() { "Mailbox" } else { title },
        body,
        true,
        None,
    )
}

/// 同步本轮结束后的 Windows Toast 摘要（最新 Inbox + 未读合计）。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
#[allow(clippy::needless_pass_by_value, reason = "保持既有请求参数签名")]
pub fn notification_new_mail_toast_summary(
    request: NewMailToastSummaryRequestDto,
) -> Result<Option<NewMailToastSummaryDto>, String> {
    let NewMailToastSummaryRequestDto { new_count } = request;
    if new_count == 0 {
        return Ok(None);
    }
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    Ok(store
        .new_mail_toast_summary(new_count)
        .map_err(|error| error.to_string())?
        .map(NewMailToastSummaryDto::from_summary))
}

/// 通知新邮件候选。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn notification_new_mail_candidate(
    request: NewMailNotificationCandidateRequestDto,
) -> Result<Option<NewMailNotificationDto>, String> {
    let NewMailNotificationCandidateRequestDto {
        message_id,
        is_new_delivery,
        max_subject_chars,
    } = request;
    let message_id = Uuid::parse_str(&message_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    Ok(store
        .new_mail_notification_candidate(
            message_id,
            is_new_delivery,
            max_subject_chars.unwrap_or(80),
        )
        .map_err(|error| error.to_string())?
        .map(NewMailNotificationDto::from_notification))
}

/// 通知新邮件判定。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn notification_new_mail_decision(
    request: NewMailNotificationDecisionRequestDto,
) -> Result<Option<NewMailNotificationDecisionDto>, String> {
    let NewMailNotificationDecisionRequestDto {
        message_id,
        is_new_delivery,
        max_subject_chars,
        minute_of_day,
    } = request;
    let message_id = Uuid::parse_str(&message_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    Ok(store
        .new_mail_notification_decision(
            message_id,
            is_new_delivery,
            max_subject_chars.unwrap_or(80),
            minute_of_day,
        )
        .map_err(|error| error.to_string())?
        .map(NewMailNotificationDecisionDto::from_decision))
}

/// 通知标记已投递。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn notification_mark_delivered(
    request: MailNotificationDeliveredRequestDto,
) -> Result<(), String> {
    let MailNotificationDeliveredRequestDto {
        message_id,
        delivered_at_epoch_secs,
    } = request;
    let message_id = Uuid::parse_str(&message_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .record_mail_notification_delivered(message_id, delivered_at_epoch_secs)
        .map_err(|error| error.to_string())
}

/// 新增或更新通知偏好。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn notification_preference_upsert(
    request: NotificationPreferenceUpsertRequestDto,
) -> Result<NotificationPreferenceDto, String> {
    let preference = request.into_preference()?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .upsert_notification_preference(&preference)
        .map_err(|error| error.to_string())?;
    Ok(NotificationPreferenceDto::from_preference(&preference))
}

/// 列出通知偏好。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn notification_preference_list(
    request: NotificationPreferenceListRequestDto,
) -> Result<Vec<NotificationPreferenceDto>, String> {
    let NotificationPreferenceListRequestDto { account_id } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    Ok(store
        .list_notification_preferences(account_id)
        .map_err(|error| error.to_string())?
        .iter()
        .map(NotificationPreferenceDto::from_preference)
        .collect())
}

/// 通知偏好生效。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn notification_preference_effective(
    request: NotificationPreferenceEffectiveRequestDto,
) -> Result<NotificationPreferenceDto, String> {
    let NotificationPreferenceEffectiveRequestDto {
        account_id,
        folder_id,
    } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let folder_id = folder_id
        .as_deref()
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let preference = store
        .effective_notification_preference(account_id, folder_id)
        .map_err(|error| error.to_string())?;
    Ok(NotificationPreferenceDto::from_preference(&preference))
}

/// 清除通知偏好。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn notification_preference_clear(
    request: NotificationPreferenceClearRequestDto,
) -> Result<(), String> {
    let NotificationPreferenceClearRequestDto {
        account_id,
        folder_id,
    } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let folder_id = folder_id
        .as_deref()
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .clear_notification_preference(account_id, folder_id)
        .map_err(|error| error.to_string())
}

/// 新增或更新免未打扰。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn do_not_disturb_upsert(
    request: DoNotDisturbScheduleDto,
) -> Result<DoNotDisturbScheduleDto, String> {
    let schedule = request.into_schedule();
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .upsert_do_not_disturb_schedule(&schedule)
        .map_err(|error| error.to_string())?;
    Ok(DoNotDisturbScheduleDto::from_schedule(&schedule))
}

/// 读取免未打扰。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn do_not_disturb_get() -> Result<DoNotDisturbScheduleDto, String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let schedule = store
        .do_not_disturb_schedule()
        .map_err(|error| error.to_string())?;
    Ok(DoNotDisturbScheduleDto::from_schedule(&schedule))
}

/// `do``not``disturb`活动。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn do_not_disturb_active(
    request: DoNotDisturbActiveRequestDto,
) -> Result<DoNotDisturbActiveDto, String> {
    let DoNotDisturbActiveRequestDto {
        minute_of_day,
        is_vip,
    } = request;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    Ok(DoNotDisturbActiveDto {
        active: store
            .do_not_disturb_active_at(minute_of_day, is_vip.unwrap_or(false))
            .map_err(|error| error.to_string())?,
    })
}

// === 以下 helper 函数从 main.rs 迁入 ===

pub(crate) fn parse_notification_mode(value: &str) -> Result<NotificationMode, String> {
    NotificationMode::parse(value).ok_or_else(|| format!("unknown notification mode: {value}"))
}

pub(crate) fn notification_priority_as_str(priority: NotificationPriority) -> &'static str {
    priority.as_str()
}
