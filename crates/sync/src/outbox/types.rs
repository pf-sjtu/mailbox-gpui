use super::*;

/// 一个 outbox 操作解析出的、与网络无关的回放动作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlannedOutboxAction {
    /// 移动邮件到目标文件夹。
    Move {
        /// 本地邮件 ID。
        message_id: MessageId,
        /// 目标文件夹。
        target_folder_id: FolderId,
    },
    /// 复制邮件到目标文件夹。
    Copy {
        /// 源邮件 ID。
        source_message_id: MessageId,
        /// 目标文件夹。
        target_folder_id: FolderId,
        /// 本地已插入的副本 ID；回放成功后写入目标 UID / EWS `ItemId`。
        new_message_id: Option<MessageId>,
    },
    /// 写回标志。
    SetFlags {
        /// 本地邮件 ID。
        message_id: MessageId,
        /// 标志补丁。
        patch: FlagPatch,
    },
    /// 删除邮件。payload 必须带上远端坐标，因为本地行可能已先删。
    Delete {
        /// 本地邮件 ID（日志/幂等键）。
        message_id: MessageId,
        /// IMAP mailbox 路径。
        mailbox_path: Option<String>,
        /// IMAP UID。
        uid: Option<u32>,
        /// EWS `ItemId`。
        ews_item_id: Option<String>,
    },
    /// 在服务端创建文件夹。
    CreateFolder {
        /// 文件夹路径。
        path: String,
    },
    /// 在服务端删除文件夹。
    DeleteFolder {
        /// 文件夹路径。
        path: String,
    },
    /// 在服务端重命名文件夹。
    RenameFolder {
        /// 原路径。
        from: String,
        /// 新路径。
        to: String,
    },
    /// 在服务端移动文件夹（EWS 等）。
    MoveFolder {
        /// 服务端文件夹 Id。
        remote_folder_id: String,
        /// 目标父：`root` / `folder` / `distinguished`。
        to_parent_kind: String,
        /// 目标父远端 Id（root 时为空）。
        to_parent_remote_id: Option<String>,
    },
    /// 追加草稿到服务端。
    AppendDraft {
        /// 草稿邮件 ID。
        message_id: MessageId,
        /// 目标文件夹。
        folder_id: FolderId,
    },
    /// 发送出站邮件（由专用 SMTP/EmailSubmission 路径处理）。
    Send,
    /// 订阅/退订文件夹。
    SetFolderSubscription {
        /// IMAP mailbox 路径。
        path: String,
        /// 是否订阅。
        subscribed: bool,
    },
}

/// outbox 回放策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutboxReplayPolicy {
    /// 每轮最多回放的操作数。
    pub batch_limit: u32,
}

impl Default for OutboxReplayPolicy {
    fn default() -> Self {
        Self { batch_limit: 50 }
    }
}

/// outbox 回放结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutboxReplayReport {
    /// 本轮尝试的操作数。
    pub attempted: usize,
    /// 成功完成的操作数。
    pub succeeded: usize,
    /// 记录为待重试的操作数。
    pub retried: usize,
    /// 永久失败、不再入队重试的操作数。
    pub failed: usize,
}
