use crate::*;

const CANDIDATE_TARGET_SQL: &str = "CASE WHEN json_valid(candidate.payload_json) THEN COALESCE(json_extract(candidate.payload_json, '$.message_id'), json_extract(candidate.payload_json, '$.source_message_id')) END";
const EARLIER_TARGET_SQL: &str = "CASE WHEN json_valid(earlier.payload_json) THEN COALESCE(json_extract(earlier.payload_json, '$.message_id'), json_extract(earlier.payload_json, '$.source_message_id')) END";

/// 在给定事务内插入一条 outbox 意图（组合事务共用，不嵌套 BEGIN）。
pub(crate) fn insert_outbox_operation_in_tx(
    tx: &rusqlite::Connection,
    operation: &OutboxOperation,
) -> AppResult<()> {
    coalesce_pending_flag(tx, operation)?;
    tx.prepare_cached(
        "INSERT INTO outbox_operations (
            id, account_id, op_kind, payload_json, status, retry_count, last_error_json
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )
    .map_err(|error| storage_error(&error))?
    .execute((
        operation.id.to_string(),
        operation.account_id.to_string(),
        operation.kind.as_str(),
        operation.payload_json.as_str(),
        operation.status.as_str(),
        i64::from(operation.retry_count),
        operation.last_error_json.as_deref(),
    ))
    .map_err(|error| storage_error(&error))?;
    Ok(())
}

fn scalar_flag_target(operation: &OutboxOperation) -> Option<(String, &'static str)> {
    if operation.kind != OutboxOperationKind::SetFlags
        || operation.status != OutboxOperationStatus::Pending
        || operation.retry_count != 0
        || operation.last_error_json.is_some()
    {
        return None;
    }
    let payload: serde_json::Value = serde_json::from_str(&operation.payload_json).ok()?;
    let fields = payload.as_object()?;
    if fields.len() != 2 {
        return None;
    }
    let field = ["seen", "flagged"]
        .into_iter()
        .find(|key| payload[*key].is_boolean())?;
    Some((payload["message_id"].as_str()?.to_owned(), field))
}

fn coalesce_pending_flag(tx: &rusqlite::Connection, operation: &OutboxOperation) -> AppResult<()> {
    let Some((message_id, field)) = scalar_flag_target(operation) else {
        return Ok(());
    };
    // 先取同邮件最新的活跃操作，再判断它是否可覆盖。迁移、复制、自定义关键字、
    // 已认领和已产生不确定结果的任务都是顺序屏障。
    tx.execute(
        "DELETE FROM outbox_operations
         WHERE rowid = (
             SELECT rowid FROM outbox_operations candidate
             WHERE account_id = ?1 AND status IN ('pending', 'running', 'failed_reconciliation')
               AND CASE WHEN json_valid(payload_json) THEN
                   json_extract(payload_json, '$.message_id') = ?2 OR
                   json_extract(payload_json, '$.source_message_id') = ?2 OR
                   json_extract(payload_json, '$.new_message_id') = ?2 END
             ORDER BY created_at DESC, rowid DESC LIMIT 1
         )
           AND op_kind = 'set_flags' AND status = 'pending' AND retry_count = 0
           AND last_error_json IS NULL AND requires_remote_verification = 0
           AND claim_owner IS NULL
           AND CASE WHEN json_valid(payload_json) THEN
               json_extract(payload_json, '$.message_id') = ?2
               AND json_type(payload_json, ?3) IN ('true', 'false')
               AND (SELECT COUNT(*) FROM json_each(payload_json)) = 2 END",
        (
            operation.account_id.to_string(),
            message_id,
            format!("$.{field}"),
        ),
    )
    .map_err(|error| storage_error(&error))?;
    Ok(())
}

fn causal_unblocked_sql() -> String {
    format!(
        "NOT EXISTS (
            SELECT 1 FROM outbox_operations AS earlier
            WHERE earlier.account_id = candidate.account_id
              AND earlier.status IN ('pending', 'running')
              AND (earlier.created_at < candidate.created_at
                   OR (earlier.created_at = candidate.created_at AND earlier.rowid < candidate.rowid))
              AND ({CANDIDATE_TARGET_SQL}) IS NOT NULL
              AND ({EARLIER_TARGET_SQL}) = ({CANDIDATE_TARGET_SQL})
        )"
    )
}

impl MailboxStore {
    /// 写入离线待执行操作。
    pub fn enqueue_outbox_operation(&self, operation: &OutboxOperation) -> AppResult<()> {
        if !self.conn.is_autocommit() {
            return insert_outbox_operation_in_tx(&self.conn, operation);
        }
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(|error| storage_error(&error))?;
        insert_outbox_operation_in_tx(&tx, operation)?;
        tx.commit().map_err(|error| storage_error(&error))
    }

    /// 单事务批量写入离线待执行操作（批量标记等场景的 outbox 入队）。
    pub fn enqueue_outbox_operations(&self, operations: &[OutboxOperation]) -> AppResult<()> {
        if operations.is_empty() {
            return Ok(());
        }
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        for operation in operations {
            insert_outbox_operation_in_tx(&tx, operation)?;
        }
        tx.commit().map_err(|error| storage_error(&error))
    }

    /// 原子认领一条 pending 操作：`pending` → `running`。
    pub fn claim_outbox_operation(
        &self,
        operation_id: mailbox_core::OutboxOperationId,
    ) -> AppResult<bool> {
        let changed = self
            .conn
            .prepare_cached(
                "UPDATE outbox_operations
                 SET status = 'running',
                     claimed_at_epoch_secs = CAST(strftime('%s', 'now') AS INTEGER),
                     claim_owner = 'legacy', updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?1 AND status = 'pending' AND requires_remote_verification = 0",
            )
            .map_err(|error| storage_error(&error))?
            .execute([operation_id.to_string()])
            .map_err(|error| storage_error(&error))?;
        Ok(changed > 0)
    }

    /// 原子认领已到期的操作，并记录 worker 身份；同邮件存在更早未完成操作时跳过，避免跨邮件队头阻塞。
    pub fn claim_due_outbox_operation(
        &self,
        operation_id: mailbox_core::OutboxOperationId,
        claim_owner: &str,
        now_epoch_secs: i64,
    ) -> AppResult<bool> {
        let sql = format!(
            "UPDATE outbox_operations AS candidate
             SET status = 'running', claimed_at_epoch_secs = ?1, claim_owner = ?2,
                 updated_at = CURRENT_TIMESTAMP
             WHERE candidate.id = ?3 AND candidate.status = 'pending'
               AND candidate.requires_remote_verification = 0
               AND candidate.next_attempt_at_epoch_secs <= ?1 AND {}",
            causal_unblocked_sql()
        );
        let changed = self
            .conn
            .prepare_cached(&sql)
            .map_err(|error| storage_error(&error))?
            .execute((now_epoch_secs, claim_owner, operation_id.to_string()))
            .map_err(|error| storage_error(&error))?;
        Ok(changed > 0)
    }

    /// 按公平优先级原子认领下一条到期且因果就绪的操作（新鲜操作优先，同邮件保序，不阻塞其他邮件）。
    pub fn claim_next_due_outbox_operation(
        &self,
        claim_owner: &str,
        now_epoch_secs: i64,
    ) -> AppResult<Option<OutboxOperation>> {
        let select_sql = format!(
            "SELECT candidate.id, candidate.account_id, candidate.op_kind, candidate.payload_json,
                    candidate.status, candidate.retry_count, candidate.last_error_json
             FROM outbox_operations AS candidate
             WHERE candidate.status = 'pending' AND candidate.requires_remote_verification = 0
               AND candidate.next_attempt_at_epoch_secs <= ?1 AND {}
             ORDER BY candidate.requires_remote_verification ASC,
                      candidate.next_attempt_at_epoch_secs ASC,
                      candidate.created_at ASC, candidate.rowid ASC
             LIMIT 1",
            causal_unblocked_sql()
        );
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        let candidate = {
            let mut stmt = tx
                .prepare_cached(&select_sql)
                .map_err(|error| storage_error(&error))?;
            stmt.query_row([now_epoch_secs], outbox_operation_from_row)
                .optional()
                .map_err(|error| storage_error(&error))?
        };
        let Some(mut op) = candidate else {
            tx.commit().map_err(|error| storage_error(&error))?;
            return Ok(None);
        };
        let changed = tx
            .prepare_cached(
                "UPDATE outbox_operations
                 SET status = 'running', claimed_at_epoch_secs = ?1, claim_owner = ?2,
                     updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?3 AND status = 'pending'",
            )
            .map_err(|error| storage_error(&error))?
            .execute((now_epoch_secs, claim_owner, op.id.to_string()))
            .map_err(|error| storage_error(&error))?;
        tx.commit().map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Ok(None);
        }
        op.status = OutboxOperationStatus::Running;
        Ok(Some(op))
    }

    /// 将未完成的 `running` 认领放回 `pending`（锁定中断，尚未执行完副作用）。
    pub fn release_outbox_operation_claim(
        &self,
        operation_id: mailbox_core::OutboxOperationId,
    ) -> AppResult<bool> {
        let changed = self
            .conn
            .prepare_cached(
                "UPDATE outbox_operations
                 SET status = 'pending', claimed_at_epoch_secs = NULL, claim_owner = NULL,
                     updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?1 AND status = 'running'",
            )
            .map_err(|error| storage_error(&error))?
            .execute([operation_id.to_string()])
            .map_err(|error| storage_error(&error))?;
        Ok(changed > 0)
    }

    /// 将卡住的 `running` 认领转为需远端核对的 `pending`。`older_than_minutes <= 0` 立即回收全部。
    pub fn release_stale_outbox_running(&self, older_than_minutes: i64) -> AppResult<u32> {
        let modifier = if older_than_minutes <= 0 {
            "+0 minutes".to_owned()
        } else {
            format!("-{older_than_minutes} minutes")
        };
        let changed = self
            .conn
            .prepare_cached(
                "UPDATE outbox_operations
                 SET status = 'pending', claimed_at_epoch_secs = NULL, claim_owner = NULL,
                     requires_remote_verification = 1,
                     last_error_json = '{\"code\":\"OUTBOX_STALE_RUNNING_OUTCOME_UNKNOWN\"}',
                     updated_at = CURRENT_TIMESTAMP
                 WHERE status = 'running'
                   AND claimed_at_epoch_secs <= CAST(strftime('%s', 'now', ?1) AS INTEGER)",
            )
            .map_err(|error| storage_error(&error))?
            .execute([modifier])
            .map_err(|error| storage_error(&error))?;
        u32::try_from(changed).map_err(|error| AppError::Storage {
            code: "OUTBOX_STALE_COUNT".to_owned(),
            message: error.to_string(),
            retryable: false,
        })
    }

    /// 按 FIFO 拉取待回放离线操作。
    pub fn list_pending_outbox_operations(&self, limit: u32) -> AppResult<Vec<OutboxOperation>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut statement = self
            .conn
            .prepare_cached(
                "SELECT id, account_id, op_kind, payload_json, status, retry_count, last_error_json
                 FROM outbox_operations WHERE status = 'pending' ORDER BY created_at, rowid LIMIT ?1",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([i64::from(limit)], outbox_operation_from_row)
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 按账户公平与同邮件因果顺序列出可回放操作：隔离/退避项不阻塞同账户其他邮件的新鲜操作。
    pub fn list_due_outbox_operations(
        &self,
        now_epoch_secs: i64,
        limit: u32,
    ) -> AppResult<Vec<OutboxOperation>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let sql = format!(
            "WITH eligible AS (
                 SELECT candidate.id, candidate.account_id, candidate.op_kind, candidate.payload_json,
                        candidate.status, candidate.retry_count, candidate.last_error_json,
                        candidate.requires_remote_verification, candidate.next_attempt_at_epoch_secs,
                        candidate.created_at, candidate.rowid AS queue_order
                 FROM outbox_operations AS candidate
                 WHERE candidate.status = 'pending' AND candidate.requires_remote_verification = 0
                   AND candidate.next_attempt_at_epoch_secs <= ?1 AND {}
             ), ranked AS (
                 SELECT *, ROW_NUMBER() OVER (
                     PARTITION BY account_id
                     ORDER BY requires_remote_verification ASC, next_attempt_at_epoch_secs ASC,
                              created_at ASC, queue_order ASC
                 ) AS account_rank FROM eligible
             )
             SELECT id, account_id, op_kind, payload_json, status, retry_count, last_error_json
             FROM ranked WHERE account_rank = 1
             ORDER BY requires_remote_verification ASC, next_attempt_at_epoch_secs ASC,
                      created_at ASC, queue_order ASC
             LIMIT ?2",
            causal_unblocked_sql()
        );
        let mut statement = self
            .conn
            .prepare_cached(&sql)
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map(
                (now_epoch_secs, i64::from(limit)),
                outbox_operation_from_row,
            )
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mailbox_core::{Account, AccountStatus, AuthType, ProtocolKind};
    use uuid::Uuid;

    fn seed_account(store: &MailboxStore) -> Uuid {
        let id = Uuid::new_v4();
        store
            .insert_account(&Account {
                id,
                email: format!("{id}@example.com"),
                display_name: "Test".to_owned(),
                protocol: ProtocolKind::ImapSmtp,
                auth_type: AuthType::Password,
                status: AccountStatus::Active,
            })
            .expect("account");
        id
    }

    fn make_op(account_id: Uuid, kind: OutboxOperationKind, msg_id: Uuid) -> OutboxOperation {
        OutboxOperation {
            id: Uuid::new_v4(),
            account_id,
            kind,
            payload_json: serde_json::json!({ "message_id": msg_id }).to_string(),
            status: OutboxOperationStatus::Pending,
            retry_count: 0,
            last_error_json: None,
        }
    }

    #[test]
    fn claim_next_due_avoids_hol_blocking_and_preserves_per_message_causal_order() {
        let store = MailboxStore::open(":memory:").expect("store");
        let acct = seed_account(&store);
        let msg_a = Uuid::new_v4();
        let msg_b = Uuid::new_v4();

        let a_move = make_op(acct, OutboxOperationKind::Move, msg_a);
        let a_delete = make_op(acct, OutboxOperationKind::Delete, msg_a);
        let b_flags = make_op(acct, OutboxOperationKind::SetFlags, msg_b);
        for op in [&a_move, &a_delete, &b_flags] {
            store.enqueue_outbox_operation(op).expect("enqueue");
        }
        // 隔离 msg_a 的 Move；msg_a 的 Delete 必须等待，但 msg_b 应立即可认领
        store
            .require_outbox_operation_remote_verification(a_move.id, r#"{"code":"UNKNOWN"}"#)
            .expect("isolate");
        let claimed = store
            .claim_next_due_outbox_operation("w1", 100)
            .expect("claim")
            .expect("b_flags claimed");
        assert_eq!(claimed.id, b_flags.id);
        assert_eq!(claimed.status, OutboxOperationStatus::Running);
        assert!(
            store
                .claim_next_due_outbox_operation("w1", 100)
                .expect("claim next")
                .is_none(),
            "a_delete must wait while a_move is unfinished"
        );
        // 核对确认未执行并完成后，a_delete 才可认领
        store
            .apply_outbox_reconciliation_result(
                a_move.id,
                OutboxReconciliationResult::ConfirmedNotApplied,
                100,
            )
            .expect("confirm not applied");
        let first = store
            .claim_next_due_outbox_operation("w1", 100)
            .expect("claim move")
            .expect("move");
        assert_eq!(first.id, a_move.id);
        store
            .mark_outbox_operation_succeeded(a_move.id)
            .expect("done");
        let second = store
            .claim_next_due_outbox_operation("w1", 100)
            .expect("claim delete")
            .expect("delete");
        assert_eq!(second.id, a_delete.id);
    }
}
