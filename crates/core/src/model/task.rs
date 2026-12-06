use super::*;

/// 待办优先级。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TaskPriority {
    /// 低优先级。
    Low,
    /// 普通优先级。
    Normal,
    /// 高优先级。
    High,
}

impl TaskPriority {
    /// 稳定数据库表示。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Normal => "normal",
            Self::High => "high",
        }
    }
}

/// 待办状态。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    /// 未完成。
    Open,
    /// 已完成。
    Completed,
}

impl TaskStatus {
    /// 稳定数据库表示。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Completed => "completed",
        }
    }
}

/// 待办事项。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TaskItem {
    /// 待办 ID。
    pub id: TaskId,
    /// 所属账户。
    pub account_id: AccountId,
    /// 标题。
    pub title: String,
    /// 描述。
    pub description: Option<String>,
    /// 截止时间 epoch 秒。
    pub due_at_epoch_secs: Option<i64>,
    /// 提醒时间 epoch 秒。
    pub reminder_at_epoch_secs: Option<i64>,
    /// 优先级。
    pub priority: TaskPriority,
    /// 状态。
    pub status: TaskStatus,
    /// 完成时间 epoch 秒。
    pub completed_at_epoch_secs: Option<i64>,
    /// 来源邮件账户。
    pub source_account_id: Option<AccountId>,
    /// 来源邮件 ID。
    pub source_message_id: Option<MessageId>,
    /// 同步/冲突版本号。
    pub rev: i64,
}
