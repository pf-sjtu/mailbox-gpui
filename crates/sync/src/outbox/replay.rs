use super::*;

/// 单个 outbox 操作执行器。
#[async_trait]
pub trait OutboxReplayExecutor: Send + Sync {
    /// 回放一个 outbox 操作。
    ///
    /// # Errors
    ///
    /// 当协议、网络、鉴权或存储操作失败时返回错误。
    async fn replay_outbox_operation(&self, operation: &OutboxOperation) -> AppResult<()>;
}

/// 按 FIFO 回放一批 pending outbox 操作。
///
/// # Errors
///
/// 当读取队列或写回操作状态失败时返回错误。
pub async fn replay_pending_outbox<E>(
    store: &MailboxStore,
    executor: &E,
    policy: OutboxReplayPolicy,
) -> AppResult<OutboxReplayReport>
where
    E: OutboxReplayExecutor,
{
    store.release_stale_outbox_running(15)?;
    let operations = store.list_pending_outbox_operations(policy.batch_limit)?;
    let mut report = OutboxReplayReport {
        attempted: 0,
        succeeded: 0,
        retried: 0,
        failed: 0,
    };
    for operation in operations {
        if !store.claim_outbox_operation(operation.id)? {
            continue;
        }
        report.attempted += 1;
        match executor.replay_outbox_operation(&operation).await {
            Ok(()) => {
                store.mark_outbox_operation_succeeded(operation.id)?;
                report.succeeded += 1;
            }
            Err(error) if error.is_retryable() => {
                store.mark_outbox_operation_retry(operation.id, &app_error_json(&error))?;
                report.retried += 1;
            }
            Err(error) => {
                store.mark_outbox_operation_failed(operation.id, &app_error_json(&error))?;
                report.failed += 1;
            }
        }
    }
    Ok(report)
}

pub(crate) fn app_error_json(error: &AppError) -> String {
    serde_json::to_string(error).unwrap_or_else(|serialization_error| {
        format!(
            r#"{{"category":"internal","code":"ERROR_SERIALIZE_FAILED","message":"{serialization_error}"}}"#
        )
    })
}
