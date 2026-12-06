// notifications 领域的 DTO 定义，从 dtos.rs 拆出。
// 通过 `use crate::*` 继承 main.rs 的顶层 use（与 dtos 父模块的 `use super::*` 等效路径）。
#![allow(clippy::struct_excessive_bools, clippy::too_many_arguments)]
#[allow(clippy::wildcard_imports)]
use crate::*;

/// 新邮件通知候选请求参数。
#[derive(Debug, Deserialize)]
pub struct NewMailNotificationCandidateRequestDto {
    /// 邮件标识。
    pub message_id: String,
    /// 是否属于首次接收。
    pub is_new_delivery: bool,
    /// 主题的字符数上限。
    pub max_subject_chars: Option<usize>,
}

/// 新邮件通知判定请求参数。
#[derive(Debug, Deserialize)]
pub struct NewMailNotificationDecisionRequestDto {
    /// 邮件标识。
    pub message_id: String,
    /// 是否属于首次接收。
    pub is_new_delivery: bool,
    /// 主题的字符数上限。
    pub max_subject_chars: Option<usize>,
    /// 本地一天中的分钟序号。
    pub minute_of_day: u16,
}

/// 新邮件通知数据。
#[derive(Debug, Serialize)]
pub struct NewMailNotificationDto {
    /// 账户标识。
    pub account_id: String,
    /// 文件夹标识。
    pub folder_id: String,
    /// 邮件标识。
    pub message_id: String,
    /// 发件人。
    pub sender: String,
    /// 主题。
    pub subject: String,
    /// `action`JSON。
    pub action_json: String,
}

/// 新邮件通知横幅摘要请求参数。
#[derive(Debug, Deserialize)]
pub struct NewMailToastSummaryRequestDto {
    /// 新数量。
    pub new_count: u32,
}

/// 新邮件通知横幅摘要数据。
#[derive(Debug, Serialize)]
pub struct NewMailToastSummaryDto {
    /// 新数量。
    pub new_count: u32,
    /// 未读数量。
    pub unread_count: u32,
    /// 发件人。
    pub sender: String,
    /// 主题。
    pub subject: String,
    /// 片段。
    pub snippet: String,
    /// 日期时间（Unix 秒）。
    pub date_epoch: Option<i64>,
    /// 账户标识。
    pub account_id: String,
    /// 文件夹标识。
    pub folder_id: String,
    /// 邮件标识。
    pub message_id: String,
    /// `action`JSON。
    pub action_json: String,
}

/// 新邮件通知判定数据。
#[derive(Debug, Serialize)]
pub struct NewMailNotificationDecisionDto {
    /// 通知。
    pub notification: NewMailNotificationDto,
    /// 优先级。
    pub priority: String,
    /// 是否强提醒。
    pub strong_reminder: bool,
    /// 是否已抑制按免打扰。
    pub suppressed_by_dnd: bool,
}

/// 邮件通知已投递请求参数。
#[derive(Debug, Deserialize)]
pub struct MailNotificationDeliveredRequestDto {
    /// 邮件标识。
    pub message_id: String,
    /// 已投递时间（Unix 秒）。
    pub delivered_at_epoch_secs: i64,
}

/// 通知偏好新增或更新请求参数。
#[derive(Debug, Deserialize)]
pub struct NotificationPreferenceUpsertRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 文件夹标识。
    pub folder_id: Option<String>,
    /// 模式。
    pub mode: String,
    /// 是否声音。
    pub sound: Option<bool>,
}

/// 通知偏好列表请求参数。
#[derive(Debug, Deserialize)]
pub struct NotificationPreferenceListRequestDto {
    /// 账户标识。
    pub account_id: String,
}

/// 通知偏好生效请求参数。
#[derive(Debug, Deserialize)]
pub struct NotificationPreferenceEffectiveRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 文件夹标识。
    pub folder_id: Option<String>,
}

/// 通知偏好清除请求参数。
#[derive(Debug, Deserialize)]
pub struct NotificationPreferenceClearRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 文件夹标识。
    pub folder_id: Option<String>,
}

/// 通知偏好数据。
#[derive(Debug, Serialize)]
pub struct NotificationPreferenceDto {
    /// 账户标识。
    pub account_id: String,
    /// 文件夹标识。
    pub folder_id: Option<String>,
    /// 模式。
    pub mode: String,
    /// 是否声音。
    pub sound: bool,
}

/// `do``not``disturb`计划数据。
#[derive(Debug, Serialize, Deserialize)]
pub struct DoNotDisturbScheduleDto {
    /// 是否启用。
    pub enabled: bool,
    /// 开始分钟。
    pub start_minute: u16,
    /// 结束分钟。
    pub end_minute: u16,
    /// 是否抑制VIP。
    pub suppress_vip: Option<bool>,
}

/// `do``not``disturb`活动请求参数。
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct DoNotDisturbActiveRequestDto {
    /// 本地一天中的分钟序号。
    pub minute_of_day: u16,
    /// 是否VIP。
    pub is_vip: Option<bool>,
}

/// `do``not``disturb`活动数据。
#[derive(Debug, Serialize)]
pub struct DoNotDisturbActiveDto {
    /// 是否活动。
    pub active: bool,
}

impl NewMailNotificationDto {
    pub(crate) fn from_notification(notification: NewMailNotification) -> Self {
        Self {
            account_id: notification.account_id.to_string(),
            folder_id: notification.folder_id.to_string(),
            message_id: notification.message_id.to_string(),
            sender: notification.sender,
            subject: notification.subject,
            action_json: notification.action_json,
        }
    }
}

impl NewMailToastSummaryDto {
    pub(crate) fn from_summary(summary: NewMailToastSummary) -> Self {
        Self {
            new_count: summary.new_count,
            unread_count: summary.unread_count,
            sender: summary.sender,
            subject: summary.subject,
            snippet: summary.snippet,
            date_epoch: summary.date_epoch,
            account_id: summary.account_id.to_string(),
            folder_id: summary.folder_id.to_string(),
            message_id: summary.message_id.to_string(),
            action_json: summary.action_json,
        }
    }
}

impl NewMailNotificationDecisionDto {
    pub(crate) fn from_decision(decision: NewMailNotificationDecision) -> Self {
        Self {
            notification: NewMailNotificationDto::from_notification(decision.notification),
            priority: notification_priority_as_str(decision.priority).to_owned(),
            strong_reminder: decision.strong_reminder,
            suppressed_by_dnd: decision.suppressed_by_dnd,
        }
    }
}

impl NotificationPreferenceUpsertRequestDto {
    pub(crate) fn into_preference(self) -> Result<NotificationPreference, String> {
        Ok(NotificationPreference {
            account_id: Uuid::parse_str(&self.account_id).map_err(|error| error.to_string())?,
            folder_id: self
                .folder_id
                .as_deref()
                .map(Uuid::parse_str)
                .transpose()
                .map_err(|error| error.to_string())?,
            mode: parse_notification_mode(&self.mode)?,
            sound: self.sound.unwrap_or(true),
        })
    }
}

impl NotificationPreferenceDto {
    pub(crate) fn from_preference(preference: &NotificationPreference) -> Self {
        Self {
            account_id: preference.account_id.to_string(),
            folder_id: preference.folder_id.map(|id| id.to_string()),
            mode: preference.mode.as_str().to_owned(),
            sound: preference.sound,
        }
    }
}

impl DoNotDisturbScheduleDto {
    pub(crate) fn into_schedule(self) -> DoNotDisturbSchedule {
        DoNotDisturbSchedule {
            enabled: self.enabled,
            start_minute: self.start_minute,
            end_minute: self.end_minute,
            suppress_vip: self.suppress_vip.unwrap_or(false),
        }
    }

    pub(crate) fn from_schedule(schedule: &DoNotDisturbSchedule) -> Self {
        Self {
            enabled: schedule.enabled,
            start_minute: schedule.start_minute,
            end_minute: schedule.end_minute,
            suppress_vip: Some(schedule.suppress_vip),
        }
    }
}
