use super::*;

/// 读取移动。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回错误字符串。
pub fn message_move(request: MessageMoveRequestDto) -> Result<MessageOperationDto, String> {
    let MessageMoveRequestDto {
        message_id,
        target_folder_id,
    } = request;
    let message_id = Uuid::parse_str(&message_id).map_err(|error| error.to_string())?;
    let target_folder_id = Uuid::parse_str(&target_folder_id).map_err(|error| error.to_string())?;
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    crate::database::service()
        .map_err(|error| error.to_string())?
        .write_blocking(move |store| {
            Ok(execute_message_move(
                store,
                &config,
                message_id,
                target_folder_id,
            ))
        })
        .map_err(|error| error.to_string())?
}

pub(crate) fn execute_message_move(
    store: &MailboxStore,
    config: &AppConfig,
    message_id: Uuid,
    target_folder_id: Uuid,
) -> Result<MessageOperationDto, String> {
    let account = account_for_message(store, message_id)?;
    account_allows_server_write_operations(&account, config)?;
    // 同夹移动为空操作：不写库、不入队，避免远端同夹 MOVE 清掉 UID 映射。
    let current_folder_id = store
        .message_envelope(message_id)
        .map_err(|error| error.to_string())?
        .folder_id;
    if current_folder_id == target_folder_id {
        return Ok(MessageOperationDto {
            message_id: message_id.to_string(),
            queued_sync_operation_id: None,
        });
    }
    // 本地移动与 outbox 意图同事务：任一失败整体回滚，不留孤儿意图。
    let operation =
        if should_enqueue_existing_message_server_ops(store, &account, config, message_id)? {
            Some(build_message_operation(
                account.id,
                OutboxOperationKind::Move,
                &json!({
                    "message_id": message_id,
                    "target_folder_id": target_folder_id,
                    "move_source_folder_id": current_folder_id,
                }),
            )?)
        } else {
            None
        };
    let queued_sync_operation_id = operation.as_ref().map(|operation| operation.id);
    let operations: &[OutboxOperation] = operation.as_slice();
    store
        .move_message_to_folder_with_outbox(message_id, target_folder_id, operations)
        .map_err(|error| error.to_string())?;
    if queued_sync_operation_id.is_some() {
        crate::outbox_worker::wake_outbox_worker();
    }
    Ok(MessageOperationDto {
        message_id: message_id.to_string(),
        queued_sync_operation_id: queued_sync_operation_id.map(|id| id.to_string()),
    })
}

/// 读取副本。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回错误字符串。
pub fn message_copy(request: MessageCopyRequestDto) -> Result<MessageOperationDto, String> {
    let MessageCopyRequestDto {
        message_id,
        target_folder_id,
    } = request;
    let source_message_id = Uuid::parse_str(&message_id).map_err(|error| error.to_string())?;
    let target_folder_id = Uuid::parse_str(&target_folder_id).map_err(|error| error.to_string())?;
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    crate::database::service()
        .map_err(|error| error.to_string())?
        .write_blocking(move |store| {
            Ok(execute_message_copy(
                store,
                &config,
                source_message_id,
                target_folder_id,
            ))
        })
        .map_err(|error| error.to_string())?
}

pub(crate) fn execute_message_copy(
    store: &MailboxStore,
    config: &AppConfig,
    source_message_id: Uuid,
    target_folder_id: Uuid,
) -> Result<MessageOperationDto, String> {
    let account = account_for_message(store, source_message_id)?;
    account_allows_server_write_operations(&account, config)?;
    let new_message_id = Uuid::new_v4();
    // 本地复制（含全文索引继承）与 outbox 意图同事务：任一失败整体回滚。
    let operation =
        if should_enqueue_existing_message_server_ops(store, &account, config, source_message_id)?
            && should_enqueue_message_copy(
                store,
                &account,
                config,
                source_message_id,
                target_folder_id,
            )
        {
            Some(build_message_operation(
                account.id,
                OutboxOperationKind::Copy,
                &json!({
                    "source_message_id": source_message_id,
                    "target_folder_id": target_folder_id,
                    "new_message_id": new_message_id,
                }),
            )?)
        } else {
            None
        };
    let queued_sync_operation_id = operation.as_ref().map(|operation| operation.id);
    let operations: &[OutboxOperation] = operation.as_slice();
    store
        .copy_message_to_folder_with_outbox(
            source_message_id,
            new_message_id,
            target_folder_id,
            operations,
        )
        .map_err(|error| error.to_string())?;
    if queued_sync_operation_id.is_some() {
        crate::outbox_worker::wake_outbox_worker();
    }
    Ok(MessageOperationDto {
        message_id: new_message_id.to_string(),
        queued_sync_operation_id: queued_sync_operation_id.map(|id| id.to_string()),
    })
}

/// 读取更新标志。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回错误字符串。
pub async fn message_update_flags(
    request: MessageUpdateFlagsRequestDto,
) -> Result<MessageOperationDto, String> {
    let MessageUpdateFlagsRequestDto {
        message_id,
        seen,
        flagged,
        pinned,
        labels,
    } = request;
    let message_id = Uuid::parse_str(&message_id).map_err(|error| error.to_string())?;
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    crate::database::service()
        .map_err(|error| error.to_string())?
        .write(move |store| {
            Ok(update_flags_and_enqueue(
                store,
                &config,
                message_id,
                seen,
                flagged,
                pinned,
                labels.as_deref(),
            ))
        })
        .await
        .map_err(|error| error.to_string())?
}

/// 本地标志/置顶/标签更新 + 条件 outbox 入队（`message_update_flags` 的实现体）。
pub(crate) fn update_flags_and_enqueue(
    store: &MailboxStore,
    config: &AppConfig,
    message_id: Uuid,
    seen: Option<bool>,
    flagged: Option<bool>,
    pinned: Option<bool>,
    labels: Option<&[String]>,
) -> Result<MessageOperationDto, String> {
    let account = account_for_message(store, message_id)?;
    // 本地标志/置顶/标签与 outbox 意图同事务：任一失败整体回滚。
    let operation =
        if should_enqueue_existing_message_server_ops(store, &account, config, message_id)? {
            Some(build_message_operation(
                account.id,
                OutboxOperationKind::SetFlags,
                &json!({
                    "message_id": message_id,
                    "seen": seen,
                    "flagged": flagged,
                    "pinned": pinned,
                    "labels": labels,
                }),
            )?)
        } else {
            None
        };
    let queued_sync_operation_id = operation.as_ref().map(|operation| operation.id.to_string());
    let operations: &[OutboxOperation] = operation.as_slice();
    store
        .update_message_state_with_outbox(
            message_id, None, seen, flagged, pinned, labels, operations,
        )
        .map_err(|error| error.to_string())?;
    if queued_sync_operation_id.is_some() {
        crate::outbox_worker::wake_outbox_worker();
    }
    Ok(MessageOperationDto {
        message_id: message_id.to_string(),
        queued_sync_operation_id,
    })
}

/// 读取一封邮件的本地标签列表(写入走 `message_update_flags` 的 `labels` 参数)。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn message_labels_get(request: MessageIdRequestDto) -> Result<Vec<String>, String> {
    crate::require_app_unlocked()?;
    let MessageIdRequestDto { message_id } = request;
    let message_id = Uuid::parse_str(&message_id).map_err(|error| error.to_string())?;
    let labels = crate::database::service()
        .map_err(|error| error.to_string())?
        .read(move |store| store.message_labels(message_id))
        .await
        .map_err(|error| error.to_string())?;
    crate::require_app_unlocked()?;
    Ok(labels)
}

/// 执行批量邮件操作并返回逐项结果。
///
/// # Errors
///
/// 校验请求或访问本地数据库失败时返回错误字符串。
#[allow(clippy::needless_pass_by_value, reason = "保持既有请求参数签名")]
pub fn message_batch(request: MessageBatchRequestDto) -> Result<MessageBatchResultDto, String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    let db = crate::database::service().map_err(|error| error.to_string())?;
    dispatch_message_batch(&request, |chunk| {
        let config = config.clone();
        db.write_blocking(move |store| Ok(execute_message_batch(store, &config, chunk)))
            .map_err(|error| error.to_string())?
    })
}

/// 前端手动设置/解锁单封邮件分类桶的请求。
#[derive(Debug, Deserialize)]
pub struct MessageSetCategoryRequestDto {
    /// 邮件标识。
    pub message_id: String,
    /// 分类分组。
    pub category_bucket: Option<String>,
}

/// 手动归类响应。
#[derive(Debug, Serialize)]
pub struct MessageSetCategoryDto {
    /// 邮件标识。
    pub message_id: String,
    /// 分类分组。
    pub category_bucket: Option<String>,
    /// 分类覆盖。
    pub category_override: Option<String>,
}

/// 手动归类锁定（`category_bucket = Some(...)`）或解锁重算（`None`）。
///
/// # Errors
///
/// 校验请求或访问本地数据库失败时返回错误字符串。
pub async fn message_set_category(
    request: MessageSetCategoryRequestDto,
) -> Result<MessageSetCategoryDto, String> {
    let message_id = Uuid::parse_str(&request.message_id).map_err(|error| error.to_string())?;
    let parsed_bucket = match request.category_bucket.as_deref() {
        Some(raw) if !raw.trim().is_empty() => Some(
            mailbox_core::CategoryBucket::parse(raw)
                .ok_or_else(|| format!("unknown category bucket: {raw}"))?,
        ),
        _ => None,
    };
    let db = crate::database::service().map_err(|error| error.to_string())?;
    db.write(move |store| store.set_message_category_override(message_id, parsed_bucket))
        .await
        .map_err(|error| error.to_string())?;
    let bucket_str = parsed_bucket.map(|b| b.as_str().to_owned());
    Ok(MessageSetCategoryDto {
        message_id: message_id.to_string(),
        category_bucket: bucket_str.clone(),
        category_override: bucket_str,
    })
}

/// 延后提醒（Snooze）请求：`snoozed_until_epoch = None` 表示立即恢复展示。
#[derive(Debug, Deserialize)]
pub struct MessageSnoozeRequestDto {
    /// 邮件标识。
    pub message_id: String,
    /// 稍后处理直到时间（Unix 秒）。
    pub snoozed_until_epoch: Option<i64>,
}

/// 延后提醒响应。
#[derive(Debug, Serialize)]
pub struct MessageSnoozeDto {
    /// 邮件标识。
    pub message_id: String,
    /// 稍后处理直到时间（Unix 秒）。
    pub snoozed_until_epoch: Option<i64>,
}

/// 设置或取消单封邮件延后提醒（Snooze）。
///
/// # Errors
///
/// 校验请求或访问本地数据库失败时返回错误字符串。
pub async fn message_snooze(request: MessageSnoozeRequestDto) -> Result<MessageSnoozeDto, String> {
    let message_id = Uuid::parse_str(&request.message_id).map_err(|error| error.to_string())?;
    let now = crate::runtime::now();
    let target = request.snoozed_until_epoch;
    let db = crate::database::service().map_err(|error| error.to_string())?;
    let effective = db
        .write(move |store| store.snooze_message(message_id, target, now))
        .await
        .map_err(|error| error.to_string())?;
    super::wake_snooze_worker();
    Ok(MessageSnoozeDto {
        message_id: message_id.to_string(),
        snoozed_until_epoch: effective,
    })
}
