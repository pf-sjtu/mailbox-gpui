//! 待办事项和关联邮件操作。

// 自动拆分自 main.rs 的领域命令模块。
// 依赖关系通过 `use super::*` 继承父模块（main.rs）的顶层 use。
#![allow(clippy::too_many_lines, clippy::too_many_arguments)]
#[allow(clippy::wildcard_imports)]
use super::*;

/// 新增或更新待办。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn task_upsert(request: TaskUpsertRequestDto) -> Result<TaskDto, String> {
    let task = request.into_task()?;
    with_db_write(move |store| {
        store.upsert_task(&task)?;
        Ok(TaskDto::from_task(task))
    })
}

/// 列出待办。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn task_list(request: TaskListRequestDto) -> Result<Vec<TaskDto>, String> {
    let TaskListRequestDto {
        account_id,
        include_completed,
    } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    with_db_read(move |store| {
        Ok(store
            .list_tasks(account_id, include_completed.unwrap_or(false))?
            .into_iter()
            .map(TaskDto::from_task)
            .collect())
    })
}

/// 完成待办。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn task_complete(request: TaskCompleteRequestDto) -> Result<(), String> {
    let TaskCompleteRequestDto {
        task_id,
        completed_at_epoch_secs,
    } = request;
    let task_id = Uuid::parse_str(&task_id).map_err(|error| error.to_string())?;
    with_db_write(move |store| store.complete_task(task_id, completed_at_epoch_secs))
}

/// 重新打开待办。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn task_reopen(request: TaskIdRequestDto) -> Result<(), String> {
    let TaskIdRequestDto { task_id } = request;
    let task_id = Uuid::parse_str(&task_id).map_err(|error| error.to_string())?;
    with_db_write(move |store| store.reopen_task(task_id))
}

/// 待办从邮件创建。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn task_from_message(request: TaskFromMessageRequestDto) -> Result<TaskDto, String> {
    let TaskFromMessageRequestDto {
        message_id,
        due_at_epoch_secs,
        priority,
    } = request;
    let message_id = Uuid::parse_str(&message_id).map_err(|error| error.to_string())?;
    let priority = parse_task_priority(&priority)?;
    with_db_write(move |store| {
        Ok(TaskDto::from_task(store.create_task_from_message(
            message_id,
            due_at_epoch_secs,
            priority,
        )?))
    })
}

/// 待办来源。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub fn task_source(request: TaskIdRequestDto) -> Result<MessageEnvelopeDto, String> {
    crate::require_app_unlocked()?;
    let TaskIdRequestDto { task_id } = request;
    let id = Uuid::parse_str(&task_id).map_err(|error| error.to_string())?;
    with_db_read(move |store| {
        let task = store.task_by_id(id)?;
        let (Some(account_id), Some(message_id)) = (task.source_account_id, task.source_message_id)
        else {
            return Err(AppError::validation(
                "TASK_SOURCE_UNAVAILABLE",
                "这项待办没有可用的来源邮件",
            ));
        };
        let message = store
            .message_envelope(message_id)
            .map_err(|_| AppError::validation("TASK_SOURCE_UNAVAILABLE", "来源邮件已不可用"))?;
        if message.account_id != account_id {
            return Err(AppError::validation(
                "TASK_SOURCE_UNAVAILABLE",
                "来源邮件账户已不可用",
            ));
        }
        Ok(MessageEnvelopeDto::from_envelope(message))
    })
}

// === 以下 helper 函数从 main.rs 迁入 ===

pub(crate) fn parse_task_priority(value: &str) -> Result<TaskPriority, String> {
    match value {
        "low" => Ok(TaskPriority::Low),
        "normal" => Ok(TaskPriority::Normal),
        "high" => Ok(TaskPriority::High),
        other => Err(format!("unknown task priority: {other}")),
    }
}

pub(crate) fn parse_task_status(value: &str) -> Result<TaskStatus, String> {
    match value {
        "open" => Ok(TaskStatus::Open),
        "completed" => Ok(TaskStatus::Completed),
        other => Err(format!("unknown task status: {other}")),
    }
}
