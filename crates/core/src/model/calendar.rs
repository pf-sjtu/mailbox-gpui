use super::*;

/// 日历提醒方式。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CalendarReminderMethod {
    /// 桌面展示提醒。
    Display,
    /// 邮件提醒。
    Email,
}

impl CalendarReminderMethod {
    /// 稳定数据库表示。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Display => "display",
            Self::Email => "email",
        }
    }
}

/// 日历提醒。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CalendarReminder {
    /// 提醒 ID。
    pub id: CalendarReminderId,
    /// 所属事件。
    pub event_id: CalendarEventId,
    /// 相对开始时间的分钟偏移，负数表示提前。
    pub offset_minutes: i32,
    /// 提醒方式。
    pub method: CalendarReminderMethod,
    /// 是否已触发。
    pub triggered: bool,
}

/// 日历事件。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CalendarEvent {
    /// 事件 ID。
    pub id: CalendarEventId,
    /// 所属账户。
    pub account_id: AccountId,
    /// 标题。
    pub title: String,
    /// 开始时间 epoch 秒。
    pub start_epoch_secs: i64,
    /// 结束时间 epoch 秒。
    pub end_epoch_secs: i64,
    /// 是否全天。
    pub all_day: bool,
    /// IANA 时区或本地浮动时区名称。
    pub timezone: String,
    /// 地点。
    pub location: Option<String>,
    /// 描述。
    pub description: Option<String>,
    /// 参与者。
    pub attendees: Vec<EmailAddress>,
    /// 提醒列表。
    pub reminders: Vec<CalendarReminder>,
    /// 原始/简化 RRULE。
    pub rrule: Option<String>,
    /// 同步/冲突版本号。
    pub rev: i64,
}

/// 会议邀请响应。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CalendarInviteResponse {
    /// 接受。
    Accepted,
    /// 拒绝。
    Declined,
    /// 暂定。
    Tentative,
}

impl CalendarInviteResponse {
    /// iCalendar `PARTSTAT` 表示。
    #[must_use]
    pub const fn partstat(self) -> &'static str {
        match self {
            Self::Accepted => "ACCEPTED",
            Self::Declined => "DECLINED",
            Self::Tentative => "TENTATIVE",
        }
    }
}

/// 会议邀请处理结果。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CalendarInviteResult {
    /// iCalendar `METHOD`。
    pub method: String,
    /// 响应状态。
    pub partstat: String,
    /// 入库事件 ID；拒绝时为空。
    pub event_id: Option<CalendarEventId>,
    /// 是否应由发送路径发送 RSVP 回复。
    pub rsvp_reply_required: bool,
}

/// 服务端日历同步 provider。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CalendarSyncProviderKind {
    /// `CalDAV` 日历服务。
    CalDav,
    /// Microsoft Graph 日历服务。
    MicrosoftGraph,
}

impl CalendarSyncProviderKind {
    /// 稳定数据库表示。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CalDav => "caldav",
            Self::MicrosoftGraph => "microsoft_graph",
        }
    }

    /// 从稳定字符串解析 provider。
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "caldav" => Some(Self::CalDav),
            "microsoft_graph" | "graph" => Some(Self::MicrosoftGraph),
            _ => None,
        }
    }
}

/// 服务端日历同步游标。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CalendarSyncState {
    /// 所属账户。
    pub account_id: AccountId,
    /// 同步 provider。
    pub provider: CalendarSyncProviderKind,
    /// 服务端日历 ID。
    pub calendar_id: String,
    /// 通用断点游标，CalDAV 可存 sync-token。
    pub cursor: Option<String>,
    /// `CalDAV` ctag。
    pub ctag: Option<String>,
    /// Microsoft Graph delta token。
    pub delta_token: Option<String>,
    /// 最近成功同步时间。
    pub last_synced_at_epoch_secs: Option<i64>,
    /// 最近错误 JSON。
    pub last_error_json: Option<String>,
}

/// 日历同步待执行操作类型。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CalendarSyncOperationKind {
    /// 上传本地新增事件。
    UploadCreate,
    /// 上传本地更新事件。
    UploadUpdate,
    /// 上传本地删除事件。
    UploadDelete,
}

impl CalendarSyncOperationKind {
    /// 稳定数据库表示。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UploadCreate => "upload_create",
            Self::UploadUpdate => "upload_update",
            Self::UploadDelete => "upload_delete",
        }
    }

    /// 从稳定字符串解析操作类型。
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "upload_create" => Some(Self::UploadCreate),
            "upload_update" => Some(Self::UploadUpdate),
            "upload_delete" => Some(Self::UploadDelete),
            _ => None,
        }
    }
}

/// 日历同步操作状态。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CalendarSyncOperationStatus {
    /// 等待同步 worker 回放。
    Pending,
    /// 已完成。
    Done,
}

impl CalendarSyncOperationStatus {
    /// 稳定数据库表示。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Done => "done",
        }
    }

    /// 从稳定字符串解析状态。
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "pending" => Some(Self::Pending),
            "done" => Some(Self::Done),
            _ => None,
        }
    }
}

/// 日历同步待执行操作。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CalendarSyncOperation {
    /// 操作 ID。
    pub id: CalendarSyncOperationId,
    /// 所属账户。
    pub account_id: AccountId,
    /// 同步 provider。
    pub provider: CalendarSyncProviderKind,
    /// 服务端日历 ID。
    pub calendar_id: String,
    /// 本地事件 ID。
    pub event_id: Option<CalendarEventId>,
    /// 操作类型。
    pub kind: CalendarSyncOperationKind,
    /// 当前状态。
    pub status: CalendarSyncOperationStatus,
    /// 上传载荷 JSON。
    pub payload_json: Option<String>,
    /// 已知远端 etag。
    pub remote_etag: Option<String>,
    /// 创建时间。
    pub created_at_epoch_secs: i64,
    /// 完成时间。
    pub completed_at_epoch_secs: Option<i64>,
    /// 最近错误 JSON。
    pub error_json: Option<String>,
}

/// 日历同步冲突记录。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CalendarSyncConflict {
    /// 冲突 ID。
    pub id: CalendarSyncConflictId,
    /// 所属账户。
    pub account_id: AccountId,
    /// 同步 provider。
    pub provider: CalendarSyncProviderKind,
    /// 服务端日历 ID。
    pub calendar_id: String,
    /// 本地事件 ID。
    pub event_id: CalendarEventId,
    /// 检测时本地版本。
    pub local_rev: i64,
    /// 冲突远端 etag。
    pub remote_etag: Option<String>,
    /// 远端载荷 JSON，用于后续人工或策略解决。
    pub remote_payload_json: String,
    /// 检测时间。
    pub detected_at_epoch_secs: i64,
    /// 解决时间。
    pub resolved_at_epoch_secs: Option<i64>,
    /// 解决策略，如 `remote_wins` / `local_wins` / `last_modified_wins`。
    pub resolution: Option<String>,
}
