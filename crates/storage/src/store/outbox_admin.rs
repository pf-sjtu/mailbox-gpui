use crate::*;

fn failed_reconciliation_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<OutboxOperation> {
    let raw_status: String = row.get(4)?;
    let status = if raw_status == "failed_reconciliation" {
        OutboxOperationStatus::Failed
    } else {
        parse_outbox_operation_status(&raw_status)
            .map_err(|error| app_error_to_rusqlite_error(4, error))?
    };
    Ok(OutboxOperation {
        id: parse_uuid_column(row, 0)?,
        account_id: parse_uuid_column(row, 1)?,
        kind: parse_outbox_operation_kind(&row.get::<_, String>(2)?)
            .map_err(|error| app_error_to_rusqlite_error(2, error))?,
        payload_json: row.get(3)?,
        status,
        retry_count: i64_to_u32(row.get(5)?)
            .map_err(|error| app_error_to_rusqlite_error(5, error))?,
        last_error_json: row.get(6)?,
    })
}

pub(super) fn exec_cached(
    conn: &rusqlite::Connection,
    sql: &str,
    params: impl rusqlite::Params,
) -> AppResult<usize> {
    conn.prepare_cached(sql)
        .map_err(|error| storage_error(&error))?
        .execute(params)
        .map_err(|error| storage_error(&error))
}

fn query_outbox_ops<F>(
    conn: &rusqlite::Connection,
    sql: &str,
    params: impl rusqlite::Params,
    mapper: F,
) -> AppResult<Vec<OutboxOperation>>
where
    F: FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<OutboxOperation>,
{
    let mut statement = conn
        .prepare_cached(sql)
        .map_err(|error| storage_error(&error))?;
    let rows = statement
        .query_map(params, mapper)
        .map_err(|error| storage_error(&error))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|error| storage_error(&error))
}

impl MailboxStore {
    /// 返回必须先核对远端 outcome 的操作；调用方确认后才可释放自动回放。
    pub fn list_outbox_operations_requiring_verification(
        &self,
        limit: u32,
    ) -> AppResult<Vec<OutboxOperation>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        query_outbox_ops(
            &self.conn,
            "SELECT id, account_id, op_kind, payload_json, status, retry_count, last_error_json
             FROM outbox_operations WHERE status = 'pending' AND requires_remote_verification = 1
             ORDER BY rowid LIMIT ?1",
            [i64::from(limit)],
            outbox_operation_from_row,
        )
    }

    /// 远端核对 worker 的专用入口。
    pub fn list_outbox_reconciliation_operations(
        &self,
        limit: u32,
    ) -> AppResult<Vec<OutboxOperation>> {
        self.list_outbox_operations_requiring_verification(limit)
    }

    /// 只取本轮已到冷却时间的核对项，防止历史毒操作反复占用 worker。
    pub fn list_due_outbox_reconciliation_operations(
        &self,
        now_epoch_secs: i64,
        limit: u32,
    ) -> AppResult<Vec<OutboxOperation>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        query_outbox_ops(
            &self.conn,
            "SELECT id, account_id, op_kind, payload_json, status, retry_count, last_error_json
             FROM outbox_operations WHERE status = 'pending' AND requires_remote_verification = 1
               AND next_verification_at_epoch_secs <= ?1
             ORDER BY (next_verification_at_epoch_secs < 0) DESC, rowid LIMIT ?2",
            (now_epoch_secs, i64::from(limit)),
            outbox_operation_from_row,
        )
    }

    /// 应用已核验的确定性远端结果；超限的 `UNSUPPORTED_RECONCILIATION` 降级为 `failed_reconciliation`。
    pub fn apply_outbox_reconciliation_result(
        &self,
        operation_id: mailbox_core::OutboxOperationId,
        result: OutboxReconciliationResult,
        now_epoch_secs: i64,
    ) -> AppResult<()> {
        let id_str = operation_id.to_string();
        let changed = match result {
            OutboxReconciliationResult::KnownEwsMove {
                message_id, previous_item_id, item_id
            } => self.apply_verified_ews_move(&id_str, message_id, previous_item_id, item_id)?,
            OutboxReconciliationResult::KnownDone => exec_cached(
                &self.conn,
                "UPDATE outbox_operations SET status='done', requires_remote_verification=0,
                 next_verification_at_epoch_secs=0, last_error_json=NULL, updated_at=CURRENT_TIMESTAMP
                 WHERE id=?1 AND requires_remote_verification=1",
                [&id_str],
            )?,
            OutboxReconciliationResult::ConfirmedNotApplied => exec_cached(
                &self.conn,
                "UPDATE outbox_operations SET status='pending', requires_remote_verification=0,
                 cycle_retry_count=0, next_attempt_at_epoch_secs=?1,
                 next_verification_at_epoch_secs=0, updated_at=CURRENT_TIMESTAMP
                 WHERE id=?2 AND requires_remote_verification=1",
                (now_epoch_secs, &id_str),
            )?,
            OutboxReconciliationResult::Unknown { reason_code } => {
                const RECORD_CHECK: &str = "payload_json = CASE
                    WHEN json_valid(payload_json) AND json_type(payload_json) = 'object' THEN
                        json_insert(
                            CASE WHEN json_array_length(payload_json, '$.verification_history') >= 8
                                 THEN json_remove(payload_json, '$.verification_history[0]')
                                 WHEN json_type(payload_json, '$.verification_history') IS NOT 'array'
                                 THEN json_set(payload_json, '$.verification_history', json('[]'))
                                 ELSE payload_json END,
                            '$.verification_history[#]', json_object('epoch', ?4, 'code', json_extract(?2,'$.code')))
                    ELSE payload_json END";
                let Some(raw_cycle) = self
                    .conn
                    .prepare_cached(
                        "SELECT cycle_retry_count FROM outbox_operations
                         WHERE id = ?1 AND requires_remote_verification = 1",
                    )
                    .map_err(|error| storage_error(&error))?
                    .query_row([&id_str], |row| row.get::<_, i64>(0))
                    .optional()
                    .map_err(|error| storage_error(&error))?
                else {
                    return Err(outbox_operation_not_found(operation_id));
                };
                let cycle_retry = u32::try_from(raw_cycle.max(0)).unwrap_or(u32::MAX);
                let error_json = serde_json::json!({ "code": reason_code }).to_string();
                if reason_code == "UNSUPPORTED_RECONCILIATION"
                    && cycle_retry >= OUTBOX_MAX_AUTOMATIC_RETRIES - 1
                {
                    exec_cached(
                        &self.conn,
                        &format!("UPDATE outbox_operations SET status = 'failed_reconciliation',
                         requires_remote_verification = 0, next_verification_at_epoch_secs = 0,
                         retry_count = retry_count + 1, cycle_retry_count = cycle_retry_count + 1,
                         last_error_json = ?2, claimed_at_epoch_secs = NULL, claim_owner = NULL,
                         {RECORD_CHECK},
                         updated_at = CURRENT_TIMESTAMP WHERE id = ?3 AND requires_remote_verification = 1"),
                        (0_i64, error_json, &id_str, now_epoch_secs),
                    )?
                } else {
                    exec_cached(
                        &self.conn,
                        &format!("UPDATE outbox_operations SET requires_remote_verification = 1,
                         next_verification_at_epoch_secs = ?1, retry_count = retry_count + 1,
                         cycle_retry_count = cycle_retry_count + 1, last_error_json = ?2,
                         {RECORD_CHECK},
                         updated_at = CURRENT_TIMESTAMP WHERE id = ?3 AND requires_remote_verification = 1"),
                        (now_epoch_secs.saturating_add(86_400), error_json, &id_str, now_epoch_secs),
                    )?
                }
            }
        };
        if changed == 0 {
            return Err(outbox_operation_not_found(operation_id));
        }
        Ok(())
    }

    /// 查询已降级为 `failed_reconciliation` 的死对账项。
    pub fn list_failed_reconciliation_outbox_operations(
        &self,
        limit: u32,
    ) -> AppResult<Vec<OutboxOperation>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        query_outbox_ops(
            &self.conn,
            "SELECT id, account_id, op_kind, payload_json, status, retry_count, last_error_json
             FROM outbox_operations WHERE status = 'failed_reconciliation'
             ORDER BY updated_at, rowid LIMIT ?1",
            [i64::from(limit)],
            failed_reconciliation_from_row,
        )
    }

    /// 清理已降级为 `failed_reconciliation` 的死对账项；`older_than_epoch_secs` 为空时全部清理。
    pub fn purge_failed_reconciliation_outbox_operations(
        &self,
        older_than_epoch_secs: Option<i64>,
    ) -> AppResult<u32> {
        let deleted = match older_than_epoch_secs {
            Some(cutoff) => exec_cached(
                &self.conn,
                "DELETE FROM outbox_operations WHERE status = 'failed_reconciliation'
                 AND CAST(strftime('%s', updated_at) AS INTEGER) <= ?1",
                [cutoff],
            )?,
            None => exec_cached(
                &self.conn,
                "DELETE FROM outbox_operations WHERE status = 'failed_reconciliation'",
                [],
            )?,
        };
        Ok(u32::try_from(deleted).unwrap_or(u32::MAX))
    }

    /// 返回需要人工处理的完整 outbox 队列：远端 outcome 不明和永久失败均不再自动推进。
    pub fn list_outbox_operations_requiring_attention(
        &self,
        limit: u32,
    ) -> AppResult<Vec<OutboxOperation>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        query_outbox_ops(
            &self.conn,
            "SELECT id, account_id, op_kind, payload_json, status, retry_count, last_error_json
             FROM outbox_operations WHERE requires_remote_verification = 1 OR status = 'failed'
             ORDER BY updated_at, rowid LIMIT ?1",
            [i64::from(limit)],
            outbox_operation_from_row,
        )
    }

    /// 标记离线操作回放成功。
    pub fn mark_outbox_operation_succeeded(
        &self,
        operation_id: mailbox_core::OutboxOperationId,
    ) -> AppResult<()> {
        let changed = exec_cached(
            &self.conn,
            "UPDATE outbox_operations SET status = 'done', last_error_json = NULL,
             claimed_at_epoch_secs = NULL, claim_owner = NULL, updated_at = CURRENT_TIMESTAMP
             WHERE id = ?1",
            [operation_id.to_string()],
        )?;
        if changed == 0 {
            return Err(outbox_operation_not_found(operation_id));
        }
        Ok(())
    }

    /// 记录离线操作可重试失败。
    pub fn mark_outbox_operation_retry(
        &self,
        operation_id: mailbox_core::OutboxOperationId,
        error_json: &str,
    ) -> AppResult<()> {
        let now_epoch_secs = current_unix_epoch_secs().unwrap_or(0);
        self.mark_outbox_operation_retry_at(
            operation_id,
            error_json,
            now_epoch_secs,
            outbox_retry_jitter(operation_id),
        )
    }

    /// 记录可重试失败并按 5,10,20... 秒指数退避（上限 300 秒）安排下次到期。
    pub fn mark_outbox_operation_retry_at(
        &self,
        operation_id: mailbox_core::OutboxOperationId,
        error_json: &str,
        now_epoch_secs: i64,
        jitter_seconds: i64,
    ) -> AppResult<()> {
        let retry_count = self
            .conn
            .prepare_cached("SELECT cycle_retry_count FROM outbox_operations WHERE id = ?1")
            .map_err(|error| storage_error(&error))?
            .query_row([operation_id.to_string()], |row| row.get::<_, i64>(0))
            .map_err(|error| storage_error(&error))
            .and_then(|value| {
                u32::try_from(value).map_err(|error| AppError::Storage {
                    code: "OUTBOX_RETRY_COUNT".to_owned(),
                    message: error.to_string(),
                    retryable: false,
                })
            })?;
        let (status, next_attempt_at_epoch_secs) = if retry_count
            >= OUTBOX_MAX_AUTOMATIC_RETRIES - 1
        {
            ("failed", 0)
        } else {
            (
                "pending",
                now_epoch_secs
                    .saturating_add(outbox_retry_delay_seconds(retry_count + 1, jitter_seconds)),
            )
        };
        let changed = exec_cached(
            &self.conn,
            "UPDATE outbox_operations SET status = ?1, retry_count = retry_count + 1,
             cycle_retry_count = cycle_retry_count + 1, next_attempt_at_epoch_secs = ?2,
             last_error_json = ?3, claimed_at_epoch_secs = NULL, claim_owner = NULL,
             updated_at = CURRENT_TIMESTAMP WHERE id = ?4",
            (
                status,
                next_attempt_at_epoch_secs,
                error_json,
                operation_id.to_string(),
            ),
        )?;
        if changed == 0 {
            return Err(outbox_operation_not_found(operation_id));
        }
        Ok(())
    }

    /// 将 outcome 不明的写操作隔离，禁止 worker 直接重发。
    pub fn require_outbox_operation_remote_verification(
        &self,
        operation_id: mailbox_core::OutboxOperationId,
        error_json: &str,
    ) -> AppResult<()> {
        let changed = exec_cached(
            &self.conn,
            "UPDATE outbox_operations SET status = 'pending', requires_remote_verification = 1,
             last_error_json = ?1, claimed_at_epoch_secs = NULL, claim_owner = NULL,
             updated_at = CURRENT_TIMESTAMP WHERE id = ?2",
            (error_json, operation_id.to_string()),
        )?;
        if changed == 0 {
            return Err(outbox_operation_not_found(operation_id));
        }
        Ok(())
    }

    /// 核对方确认远端未执行后，释放到自动回放队列。
    pub fn approve_outbox_operation_remote_retry(
        &self,
        operation_id: mailbox_core::OutboxOperationId,
        now_epoch_secs: i64,
    ) -> AppResult<()> {
        let changed = exec_cached(
            &self.conn,
            "UPDATE outbox_operations SET requires_remote_verification = 0, cycle_retry_count = 0,
             next_attempt_at_epoch_secs = ?1, updated_at = CURRENT_TIMESTAMP
             WHERE id = ?2 AND status = 'pending' AND requires_remote_verification = 1",
            (now_epoch_secs, operation_id.to_string()),
        )?;
        if changed == 0 {
            return Err(outbox_operation_not_found(operation_id));
        }
        Ok(())
    }

    /// 记录离线操作永久失败，不再自动回放。
    pub fn mark_outbox_operation_failed(
        &self,
        operation_id: mailbox_core::OutboxOperationId,
        error_json: &str,
    ) -> AppResult<()> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(|error| storage_error(&error))?;
        super::folders_rollback::rollback_failed_reparent(&tx, operation_id)?;
        super::folders_rollback::rollback_failed_message_move(&tx, operation_id)?;
        let changed = exec_cached(
            &tx,
            "UPDATE outbox_operations SET status = 'failed', retry_count = retry_count + 1,
             last_error_json = ?1, updated_at = CURRENT_TIMESTAMP WHERE id = ?2",
            (error_json, operation_id.to_string()),
        )?;
        if changed == 0 {
            return Err(outbox_operation_not_found(operation_id));
        }
        tx.commit().map_err(|error| storage_error(&error))
    }
}
