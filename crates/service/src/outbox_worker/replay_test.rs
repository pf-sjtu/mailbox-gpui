use super::*;

/// 在不持有 store 锁的情况下回放 outbox，并在每次执行前后短暂加锁。
#[cfg(test)]
#[allow(
    clippy::too_many_lines,
    reason = "test-only legacy replay parity helper"
)]
pub(crate) async fn replay_pending_outbox_unlocked<E>(
    store: &Arc<Mutex<MailboxStore>>,
    executor: &E,
    policy: OutboxReplayPolicy,
) -> AppResult<OutboxReplayReport>
where
    E: OutboxReplayExecutor,
{
    let operations = {
        let guard = store.lock().map_err(|error| AppError::Internal {
            code: "OUTBOX_STORE_LOCK".to_owned(),
            message: error.to_string(),
            retryable: true,
        })?;
        guard.release_stale_outbox_running(15)?;
        guard.list_due_outbox_operations(current_outbox_epoch_secs(), policy.batch_limit)?
    };
    let mut report = OutboxReplayReport {
        attempted: 0,
        succeeded: 0,
        retried: 0,
        failed: 0,
    };

    for operation in operations {
        if crate::app_lock_blocks_background_work() {
            break;
        }
        {
            let guard = store.lock().map_err(|error| AppError::Internal {
                code: "OUTBOX_STORE_LOCK".to_owned(),
                message: error.to_string(),
                retryable: true,
            })?;
            if !guard.claim_due_outbox_operation(
                operation.id,
                "app-outbox-worker",
                current_outbox_epoch_secs(),
            )? {
                continue;
            }
        }
        if crate::app_lock_blocks_background_work() {
            let guard = store.lock().map_err(|error| AppError::Internal {
                code: "OUTBOX_STORE_LOCK".to_owned(),
                message: error.to_string(),
                retryable: true,
            })?;
            let _ = guard.release_outbox_operation_claim(operation.id);
            break;
        }
        report.attempted += 1;
        // 只在网络动作真正开始前取得账户级 permit；不能在整轮回放时预占多个账户。
        let _account_permit = crate::runtime::acquire_account(operation.account_id)
            .await
            .map_err(|message| AppError::Internal {
                code: "OUTBOX_ACCOUNT_GATE".to_owned(),
                message,
                retryable: true,
            })?;
        let _network_permit = crate::runtime::acquire_network_background().await;
        match tokio::time::timeout(
            Duration::from_secs(30),
            executor.replay_outbox_operation(&operation),
        )
        .await
        {
            Ok(Ok(())) => {
                let guard = store.lock().map_err(|error| AppError::Internal {
                    code: "OUTBOX_STORE_LOCK".to_owned(),
                    message: error.to_string(),
                    retryable: true,
                })?;
                guard.mark_outbox_operation_succeeded(operation.id)?;
                report.succeeded += 1;
            }
            Ok(Err(error)) => {
                let guard = store.lock().map_err(|lock_error| AppError::Internal {
                    code: "OUTBOX_STORE_LOCK".to_owned(),
                    message: lock_error.to_string(),
                    retryable: true,
                })?;
                if record_outbox_failure(&guard, operation.id, &error)? {
                    report.retried += 1;
                } else {
                    report.failed += 1;
                }
            }
            Err(_) => {
                // 写请求超时后无法判定服务端是否已接受；绝不可直接盲重发。
                let guard = store.lock().map_err(|lock_error| AppError::Internal {
                    code: "OUTBOX_STORE_LOCK".to_owned(),
                    message: lock_error.to_string(),
                    retryable: true,
                })?;
                guard.require_outbox_operation_remote_verification(
                    operation.id,
                    r#"{"code":"OUTBOX_OPERATION_TIMEOUT_OUTCOME_UNKNOWN"}"#,
                )?;
                report.failed += 1;
            }
        }
    }
    Ok(report)
}
