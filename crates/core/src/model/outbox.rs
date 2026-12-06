use super::*;

/// 离线待执行操作类型。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OutboxOperationKind {
    /// 发送出站邮件。
    Send,
    /// 追加本地草稿到服务端 Drafts 文件夹。
    AppendDraft,
    /// 同步标志变更。
    SetFlags,
    /// 移动邮件。
    Move,
    /// 复制邮件。
    Copy,
    /// 删除邮件。
    Delete,
    /// 在服务端创建文件夹。
    CreateFolder,
    /// 在服务端删除文件夹。
    DeleteFolder,
    /// 在服务端重命名文件夹。
    RenameFolder,
    /// 在服务端移动文件夹（EWS `MoveFolder` 等非 path-RENAME 协议）。
    MoveFolder,
    /// 在服务端订阅/退订文件夹。
    SetFolderSubscription,
}

impl OutboxOperationKind {
    /// 稳定小写字符串，用于本地持久化。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Send => "send",
            Self::AppendDraft => "append_draft",
            Self::SetFlags => "set_flags",
            Self::Move => "move",
            Self::Copy => "copy",
            Self::Delete => "delete",
            Self::CreateFolder => "create_folder",
            Self::DeleteFolder => "delete_folder",
            Self::RenameFolder => "rename_folder",
            Self::MoveFolder => "move_folder",
            Self::SetFolderSubscription => "set_folder_subscription",
        }
    }

    /// 从稳定字符串解析操作类型。
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "send" => Some(Self::Send),
            "append_draft" => Some(Self::AppendDraft),
            "set_flags" => Some(Self::SetFlags),
            "move" => Some(Self::Move),
            "copy" => Some(Self::Copy),
            "delete" => Some(Self::Delete),
            "create_folder" => Some(Self::CreateFolder),
            "delete_folder" => Some(Self::DeleteFolder),
            "rename_folder" => Some(Self::RenameFolder),
            "move_folder" => Some(Self::MoveFolder),
            "set_folder_subscription" => Some(Self::SetFolderSubscription),
            _ => None,
        }
    }
}

/// 离线待执行操作状态。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OutboxOperationStatus {
    /// 等待回放。
    Pending,
    /// 已被 worker 认领、正在执行。
    Running,
    /// 已成功回放。
    Done,
    /// 永久失败，不再自动重试。
    Failed,
}

impl OutboxOperationStatus {
    /// 稳定小写字符串，用于本地持久化。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }

    /// 从稳定字符串解析状态。
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "pending" => Some(Self::Pending),
            "running" => Some(Self::Running),
            "done" => Some(Self::Done),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

/// 离线待执行操作。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OutboxOperation {
    /// 操作 ID。
    pub id: OutboxOperationId,
    /// 所属账户。
    pub account_id: AccountId,
    /// 操作类型。
    pub kind: OutboxOperationKind,
    /// 操作载荷 JSON。具体 schema 由上层能力定义。
    pub payload_json: String,
    /// 当前状态。
    pub status: OutboxOperationStatus,
    /// 已重试次数。
    pub retry_count: u32,
    /// 最近一次错误 JSON。
    pub last_error_json: Option<String>,
}

/// 定时发送状态。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ScheduledSendStatus {
    /// 等待到点发送。
    Pending,
    /// 已认领、正在发送；成功后标 `Sent`，避免 SMTP 成功后状态写失败导致重发。
    Sending,
    /// 已取消，草稿仍保留。
    Cancelled,
    /// 已触发发送。
    Sent,
    /// 发送永久失败。
    Failed,
    /// 远端发送结果待核验，禁止自动重发。
    NeedsVerification,
}

impl ScheduledSendStatus {
    /// 稳定小写字符串，用于本地持久化。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Sending => "sending",
            Self::Cancelled => "cancelled",
            Self::Sent => "sent",
            Self::Failed => "failed",
            Self::NeedsVerification => "needs_verification",
        }
    }

    /// 从稳定字符串解析状态。
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "pending" => Some(Self::Pending),
            "sending" => Some(Self::Sending),
            "cancelled" => Some(Self::Cancelled),
            "sent" => Some(Self::Sent),
            "failed" => Some(Self::Failed),
            "needs_verification" => Some(Self::NeedsVerification),
            _ => None,
        }
    }
}

/// 定时发送记录。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScheduledSend {
    /// 定时任务 ID。
    pub id: ScheduledSendId,
    /// 所属账户。
    pub account_id: AccountId,
    /// 本地草稿消息 ID。
    pub draft_message_id: MessageId,
    /// 计划发送时间，Unix epoch 秒。
    pub scheduled_at_epoch_secs: i64,
    /// 状态。
    pub status: ScheduledSendStatus,
    /// SMTP/EWS 已接受后的远端 Message-ID；有值则崩溃回收时标 `Sent` 而不是 `Failed`。
    pub remote_message_id: Option<String>,
    /// 最近一次失败原因（preflight/发送错误）；成功或终态清除后为空。
    pub last_error: Option<String>,
}
