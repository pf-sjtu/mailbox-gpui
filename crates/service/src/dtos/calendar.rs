// calendar 领域的 DTO 定义，从 calendar.rs 迁入。
#![allow(clippy::struct_excessive_bools, clippy::too_many_arguments)]
#[allow(clippy::wildcard_imports)]
use crate::*;

/// 日历事件新增或更新请求参数。
#[derive(Debug, Deserialize)]
pub struct CalendarEventUpsertRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 事件标识。
    pub event_id: Option<String>,
    /// 标题。
    pub title: String,
    /// 开始Unix 秒。
    pub start_epoch_secs: i64,
    /// 结束Unix 秒。
    pub end_epoch_secs: i64,
    /// 是否全部日期。
    pub all_day: Option<bool>,
    /// 时区。
    pub timezone: String,
    /// 位置。
    pub location: Option<String>,
    /// 描述。
    pub description: Option<String>,
    /// `attendees`。
    pub attendees: Vec<ComposeAddressDto>,
    /// 提醒列表。
    pub reminders: Vec<CalendarReminderDto>,
    /// iCalendar 重复规则。
    pub rrule: Option<String>,
}

/// 日历事件列表请求参数。
#[derive(Debug, Deserialize)]
pub struct CalendarEventListRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 范围开始Unix 秒。
    pub range_start_epoch_secs: i64,
    /// 范围结束Unix 秒。
    pub range_end_epoch_secs: i64,
}

/// 日历事件标识请求参数。
#[derive(Debug, Deserialize)]
pub struct CalendarEventIdRequestDto {
    /// 事件标识。
    pub event_id: String,
}

/// 日历提醒到期请求参数。
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct CalendarReminderDueRequestDto {
    /// 当前Unix 秒。
    pub now_epoch_secs: i64,
}

/// 日历提醒标识请求参数。
#[derive(Debug, Deserialize)]
pub struct CalendarReminderIdRequestDto {
    /// 提醒标识。
    pub reminder_id: String,
}

/// 日历提醒数据。
#[derive(Debug, Serialize, Deserialize)]
pub struct CalendarReminderDto {
    /// 提醒标识。
    pub reminder_id: Option<String>,
    /// 事件标识。
    pub event_id: Option<String>,
    /// 时间偏移量（分钟）。
    pub offset_minutes: i32,
    /// `method`。
    pub method: String,
    /// 是否已触发。
    pub triggered: Option<bool>,
}

/// 日历事件数据。
#[derive(Debug, Serialize)]
pub struct CalendarEventDto {
    /// 事件标识。
    pub event_id: String,
    /// 账户标识。
    pub account_id: String,
    /// 标题。
    pub title: String,
    /// 开始Unix 秒。
    pub start_epoch_secs: i64,
    /// 结束Unix 秒。
    pub end_epoch_secs: i64,
    /// 是否全部日期。
    pub all_day: bool,
    /// 时区。
    pub timezone: String,
    /// 位置。
    pub location: Option<String>,
    /// 描述。
    pub description: Option<String>,
    /// `attendees`。
    pub attendees: Vec<ComposeAddressDto>,
    /// 提醒列表。
    pub reminders: Vec<CalendarReminderDto>,
    /// iCalendar 重复规则。
    pub rrule: Option<String>,
    /// 修订版本。
    pub rev: i64,
}

/// 日历邀请处理请求参数。
#[derive(Debug, Deserialize)]
pub struct CalendarInviteHandleRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// iCalendar。
    pub ics: String,
    /// 响应。
    pub response: String,
}

/// 日历邀请结果。
#[derive(Debug, Serialize)]
pub struct CalendarInviteResultDto {
    /// `method`。
    pub method: String,
    /// 参会状态。
    pub partstat: String,
    /// 事件标识。
    pub event_id: Option<String>,
    /// 是否需要回复参会状态。
    pub rsvp_reply_required: bool,
}

/// 日历同步状态新增或更新请求参数。
#[derive(Debug, Deserialize)]
pub struct CalendarSyncStateUpsertRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 服务商。
    pub provider: String,
    /// 日历标识。
    pub calendar_id: String,
    /// 游标。
    pub cursor: Option<String>,
    /// 服务器报告的日历集合变更标记。
    pub ctag: Option<String>,
    /// 服务端增量同步令牌。
    pub delta_token: Option<String>,
    /// 最近已同步时间（Unix 秒）。
    pub last_synced_at_epoch_secs: Option<i64>,
    /// 最近错误 JSON。
    pub last_error_json: Option<String>,
}

/// 日历同步状态读取请求参数。
#[derive(Debug, Deserialize)]
pub struct CalendarSyncStateGetRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 服务商。
    pub provider: String,
    /// 日历标识。
    pub calendar_id: String,
}

/// 日历同步状态数据。
#[derive(Debug, Serialize)]
pub struct CalendarSyncStateDto {
    /// 账户标识。
    pub account_id: String,
    /// 服务商。
    pub provider: String,
    /// 日历标识。
    pub calendar_id: String,
    /// 游标。
    pub cursor: Option<String>,
    /// 服务器报告的日历集合变更标记。
    pub ctag: Option<String>,
    /// 服务端增量同步令牌。
    pub delta_token: Option<String>,
    /// 最近已同步时间（Unix 秒）。
    pub last_synced_at_epoch_secs: Option<i64>,
    /// 最近错误 JSON。
    pub last_error_json: Option<String>,
}

/// 日历同步操作入队请求参数。
#[derive(Debug, Deserialize)]
pub struct CalendarSyncOperationEnqueueRequestDto {
    /// 操作标识。
    pub operation_id: Option<String>,
    /// 账户标识。
    pub account_id: String,
    /// 服务商。
    pub provider: String,
    /// 日历标识。
    pub calendar_id: String,
    /// 事件标识。
    pub event_id: Option<String>,
    /// 类型。
    pub kind: String,
    /// 状态。
    pub status: Option<String>,
    /// 载荷JSON。
    pub payload_json: Option<String>,
    /// 服务器资源的 `ETag`。
    pub remote_etag: Option<String>,
    /// 创建时间（Unix 秒）。
    pub created_at_epoch_secs: i64,
    /// 已完成时间（Unix 秒）。
    pub completed_at_epoch_secs: Option<i64>,
    /// 错误 JSON。
    pub error_json: Option<String>,
}

/// 日历同步操作列表请求参数。
#[derive(Debug, Deserialize)]
pub struct CalendarSyncOperationListRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 状态。
    pub status: Option<String>,
}

/// 日历同步操作完成请求参数。
#[derive(Debug, Deserialize)]
pub struct CalendarSyncOperationDoneRequestDto {
    /// 操作标识。
    pub operation_id: String,
    /// 已完成时间（Unix 秒）。
    pub completed_at_epoch_secs: i64,
}

/// 日历同步操作数据。
#[derive(Debug, Serialize)]
pub struct CalendarSyncOperationDto {
    /// 操作标识。
    pub operation_id: String,
    /// 账户标识。
    pub account_id: String,
    /// 服务商。
    pub provider: String,
    /// 日历标识。
    pub calendar_id: String,
    /// 事件标识。
    pub event_id: Option<String>,
    /// 类型。
    pub kind: String,
    /// 状态。
    pub status: String,
    /// 载荷JSON。
    pub payload_json: Option<String>,
    /// 服务器资源的 `ETag`。
    pub remote_etag: Option<String>,
    /// 创建时间（Unix 秒）。
    pub created_at_epoch_secs: i64,
    /// 已完成时间（Unix 秒）。
    pub completed_at_epoch_secs: Option<i64>,
    /// 错误 JSON。
    pub error_json: Option<String>,
}

/// 日历同步冲突记录请求参数。
#[derive(Debug, Deserialize)]
pub struct CalendarSyncConflictRecordRequestDto {
    /// 冲突标识。
    pub conflict_id: Option<String>,
    /// 账户标识。
    pub account_id: String,
    /// 服务商。
    pub provider: String,
    /// 日历标识。
    pub calendar_id: String,
    /// 事件标识。
    pub event_id: String,
    /// 本地修订版本。
    pub local_rev: i64,
    /// 服务器资源的 `ETag`。
    pub remote_etag: Option<String>,
    /// 远端载荷JSON。
    pub remote_payload_json: String,
    /// 检测到的时间（Unix 秒）。
    pub detected_at_epoch_secs: i64,
    /// 已解决时间（Unix 秒）。
    pub resolved_at_epoch_secs: Option<i64>,
    /// 解决方案。
    pub resolution: Option<String>,
}

/// 日历同步冲突列表请求参数。
#[derive(Debug, Deserialize)]
pub struct CalendarSyncConflictListRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 是否包含已解决。
    pub include_resolved: Option<bool>,
}

/// 日历同步冲突处理请求参数。
#[derive(Debug, Deserialize)]
pub struct CalendarSyncConflictResolveRequestDto {
    /// 冲突标识。
    pub conflict_id: String,
    /// 解决方案。
    pub resolution: String,
    /// 已解决时间（Unix 秒）。
    pub resolved_at_epoch_secs: i64,
}

/// 日历同步冲突数据。
#[derive(Debug, Serialize)]
pub struct CalendarSyncConflictDto {
    /// 冲突标识。
    pub conflict_id: String,
    /// 账户标识。
    pub account_id: String,
    /// 服务商。
    pub provider: String,
    /// 日历标识。
    pub calendar_id: String,
    /// 事件标识。
    pub event_id: String,
    /// 本地修订版本。
    pub local_rev: i64,
    /// 服务器资源的 `ETag`。
    pub remote_etag: Option<String>,
    /// 远端载荷JSON。
    pub remote_payload_json: String,
    /// 检测到的时间（Unix 秒）。
    pub detected_at_epoch_secs: i64,
    /// 已解决时间（Unix 秒）。
    pub resolved_at_epoch_secs: Option<i64>,
    /// 解决方案。
    pub resolution: Option<String>,
}
