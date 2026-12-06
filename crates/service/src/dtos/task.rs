// task 领域的 DTO 定义，从 dtos.rs 拆出。
// 通过 `use crate::*` 继承 main.rs 的顶层 use（与 dtos 父模块的 `use super::*` 等效路径）。
#![allow(clippy::struct_excessive_bools, clippy::too_many_arguments)]
#[allow(clippy::wildcard_imports)]
use crate::*;

/// 待办新增或更新请求参数。
#[derive(Debug, Deserialize)]
pub struct TaskUpsertRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 待办标识。
    pub task_id: Option<String>,
    /// 标题。
    pub title: String,
    /// 描述。
    pub description: Option<String>,
    /// 到期时间（Unix 秒）。
    pub due_at_epoch_secs: Option<i64>,
    /// 提醒时间（Unix 秒）。
    pub reminder_at_epoch_secs: Option<i64>,
    /// 优先级。
    pub priority: String,
    /// 状态。
    pub status: Option<String>,
    /// 已完成时间（Unix 秒）。
    pub completed_at_epoch_secs: Option<i64>,
    /// 来源账户标识。
    pub source_account_id: Option<String>,
    /// 来源邮件标识。
    pub source_message_id: Option<String>,
}

/// 待办列表请求参数。
#[derive(Debug, Deserialize)]
pub struct TaskListRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 是否包含已完成。
    pub include_completed: Option<bool>,
}

/// 待办标识请求参数。
#[derive(Debug, Deserialize)]
pub struct TaskIdRequestDto {
    /// 待办标识。
    pub task_id: String,
}

/// 待办完成请求参数。
#[derive(Debug, Deserialize)]
pub struct TaskCompleteRequestDto {
    /// 待办标识。
    pub task_id: String,
    /// 已完成时间（Unix 秒）。
    pub completed_at_epoch_secs: i64,
}

/// 待办从邮件创建请求参数。
#[derive(Debug, Deserialize)]
pub struct TaskFromMessageRequestDto {
    /// 邮件标识。
    pub message_id: String,
    /// 到期时间（Unix 秒）。
    pub due_at_epoch_secs: Option<i64>,
    /// 优先级。
    pub priority: String,
}

/// 待办数据。
#[derive(Debug, Serialize)]
pub struct TaskDto {
    /// 待办标识。
    pub task_id: String,
    /// 账户标识。
    pub account_id: String,
    /// 标题。
    pub title: String,
    /// 描述。
    pub description: Option<String>,
    /// 到期时间（Unix 秒）。
    pub due_at_epoch_secs: Option<i64>,
    /// 提醒时间（Unix 秒）。
    pub reminder_at_epoch_secs: Option<i64>,
    /// 优先级。
    pub priority: String,
    /// 状态。
    pub status: String,
    /// 已完成时间（Unix 秒）。
    pub completed_at_epoch_secs: Option<i64>,
    /// 来源账户标识。
    pub source_account_id: Option<String>,
    /// 来源邮件标识。
    pub source_message_id: Option<String>,
    /// 修订版本。
    pub rev: i64,
}

impl TaskUpsertRequestDto {
    pub(crate) fn into_task(self) -> Result<TaskItem, String> {
        Ok(TaskItem {
            id: self
                .task_id
                .as_deref()
                .map(Uuid::parse_str)
                .transpose()
                .map_err(|error| error.to_string())?
                .unwrap_or_else(Uuid::new_v4),
            account_id: Uuid::parse_str(&self.account_id).map_err(|error| error.to_string())?,
            title: self.title,
            description: self.description,
            due_at_epoch_secs: self.due_at_epoch_secs,
            reminder_at_epoch_secs: self.reminder_at_epoch_secs,
            priority: parse_task_priority(&self.priority)?,
            status: self
                .status
                .as_deref()
                .map(parse_task_status)
                .transpose()?
                .unwrap_or(TaskStatus::Open),
            completed_at_epoch_secs: self.completed_at_epoch_secs,
            source_account_id: self
                .source_account_id
                .as_deref()
                .map(Uuid::parse_str)
                .transpose()
                .map_err(|error| error.to_string())?,
            source_message_id: self
                .source_message_id
                .as_deref()
                .map(Uuid::parse_str)
                .transpose()
                .map_err(|error| error.to_string())?,
            rev: 1,
        })
    }
}

impl TaskDto {
    pub(crate) fn from_task(task: TaskItem) -> Self {
        Self {
            task_id: task.id.to_string(),
            account_id: task.account_id.to_string(),
            title: task.title,
            description: task.description,
            due_at_epoch_secs: task.due_at_epoch_secs,
            reminder_at_epoch_secs: task.reminder_at_epoch_secs,
            priority: task.priority.as_str().to_owned(),
            status: task.status.as_str().to_owned(),
            completed_at_epoch_secs: task.completed_at_epoch_secs,
            source_account_id: task.source_account_id.map(|id| id.to_string()),
            source_message_id: task.source_message_id.map(|id| id.to_string()),
            rev: task.rev,
        }
    }
}
