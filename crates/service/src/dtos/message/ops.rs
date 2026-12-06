use super::*;

/// 转发发送数据。
#[derive(Debug, Serialize)]
pub struct RelaySendDto {
    /// 已发送。
    pub sent: bool,
    /// 已发送原因或未发送的判定（如 `BlockedHopLimit`、`AlreadyReplied`）。
    pub reason: String,
}

/// 邮件移动请求参数。
#[derive(Debug, Deserialize)]
pub struct MessageMoveRequestDto {
    /// 邮件标识。
    pub message_id: String,
    /// 目标文件夹标识。
    pub target_folder_id: String,
}

/// 邮件副本请求参数。
#[derive(Debug, Deserialize)]
pub struct MessageCopyRequestDto {
    /// 邮件标识。
    pub message_id: String,
    /// 目标文件夹标识。
    pub target_folder_id: String,
}

/// 邮件更新标志请求参数。
#[derive(Debug, Deserialize)]
pub struct MessageUpdateFlagsRequestDto {
    /// 邮件标识。
    pub message_id: String,
    /// 是否已读。
    pub seen: Option<bool>,
    /// 是否已标星。
    pub flagged: Option<bool>,
    /// 是否已固定。
    pub pinned: Option<bool>,
    /// 标签。
    pub labels: Option<Vec<String>>,
}

/// 邮件批次请求参数。
#[derive(Debug, Deserialize)]
pub struct MessageBatchRequestDto {
    /// 邮件标识列表。
    pub message_ids: Vec<String>,
    /// `action`。
    pub action: MessageBatchActionDto,
    /// 批次上限。
    pub batch_limit: Option<u32>,
}

/// 邮件批次操作数据。
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MessageBatchActionDto {
    /// 标记已读。
    MarkRead,
    /// 标记未读。
    MarkUnread,
    /// 删除。
    Delete,
    /// 仅供已确认的系统文件夹清空入口使用。
    #[serde(skip_deserializing)]
    DeletePermanently,
    /// 移动到指定文件夹。
    Move {
        /// 目标文件夹标识。
        target_folder_id: String,
    },
    /// 为邮件添加标签。
    AddLabels {
        /// 要添加的标签。
        labels: Vec<String>,
    },
    /// 取消指定标签。
    RemoveLabels {
        /// 要取消的标签。
        labels: Vec<String>,
    },
    /// 标记垃圾邮件。
    MarkJunk,
}

/// 邮件操作数据。
#[derive(Debug, Serialize)]
pub struct MessageOperationDto {
    /// 邮件标识。
    pub message_id: String,
    /// 入队同步操作标识。
    pub queued_sync_operation_id: Option<String>,
}

/// 邮件批次结果。
#[derive(Debug, Serialize)]
pub struct MessageBatchResultDto {
    /// 请求的数量。
    pub requested_count: u32,
    /// 尝试数量。
    pub attempted_count: u32,
    /// 成功数量。
    pub success_count: u32,
    /// 失败数量。
    pub failure_count: u32,
    /// 入队同步操作标识列表。
    pub queued_sync_operation_ids: Vec<String>,
    /// 当前调用中各封邮件的远端移动意图，供界面跟踪结果。
    #[serde(skip)]
    pub queued_moves: std::collections::HashMap<String, Uuid>,
    /// 失败项。
    pub failures: Vec<MessageBatchFailureDto>,
}

/// 邮件批次失败数据。
#[derive(Debug, Serialize)]
pub struct MessageBatchFailureDto {
    /// 邮件标识。
    pub message_id: String,
    /// 错误信息。
    pub error: String,
}

/// 邮件撤回请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct MessageRecallRequestDto {
    /// 邮件标识。
    pub message_id: String,
    /// 已发送时间（Unix 秒）。
    pub sent_at_epoch_secs: Option<i64>,
    /// 当前Unix 秒。
    pub now_epoch_secs: Option<i64>,
    /// `recall``window`（秒）。
    pub recall_window_secs: Option<i64>,
}

/// 邮件撤回能力数据。
#[derive(Debug, Serialize)]
pub struct MessageRecallCapabilityDto {
    /// 邮件标识。
    pub message_id: String,
    /// 是否支持。
    pub supported: bool,
    /// 是否可以请求。
    pub can_request: bool,
    /// 服务商。
    pub provider: Option<String>,
    /// 到期时间（Unix 秒）。
    pub expires_at_epoch_secs: Option<i64>,
    /// 原因。
    pub reason: String,
}

/// 邮件撤回结果。
#[derive(Debug, Serialize)]
pub struct MessageRecallResultDto {
    /// 邮件标识。
    pub message_id: String,
    /// 状态。
    pub status: String,
    /// 详情。
    pub detail: String,
}
