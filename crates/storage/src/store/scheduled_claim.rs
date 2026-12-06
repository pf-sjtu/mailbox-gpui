use super::*;

const CLAIM_MINUTES: i64 = 30;

fn cutoff(minutes: i64) -> String {
    format!("-{} minutes", minutes.max(0))
}

/// 此更新与发送尝试登记同事务，过期认领不能凭缓存状态继续。
pub(super) fn renew_scheduled_claim(
    tx: &rusqlite::Transaction<'_>,
    scheduled: &ScheduledSend,
    attempt: uuid::Uuid,
) -> AppResult<()> {
    let changed = tx
        .execute(
            "UPDATE scheduled_sends SET updated_at = CURRENT_TIMESTAMP
         WHERE id = ?1 AND claim_attempt_id = ?2 AND account_id = ?3 AND draft_message_id = ?4
           AND status = 'sending' AND updated_at > datetime('now', ?5)",
            (
                scheduled.id.to_string(),
                attempt.to_string(),
                scheduled.account_id.to_string(),
                scheduled.draft_message_id.to_string(),
                cutoff(CLAIM_MINUTES),
            ),
        )
        .map_err(|error| storage_error(&error))?;
    if changed == 0 {
        return Err(AppError::validation(
            "SCHEDULED_SEND_CLAIM_LOST",
            "定时发送认领已失效",
        ));
    }
    Ok(())
}

impl MailboxStore {
    /// 外发前再检查排程和已登记的尝试仍处于本轮可发送状态。
    ///
    /// # Errors
    ///
    /// 查询失败时返回存储错误，调用方不得发信。
    pub fn claimed_scheduled_attempt_can_send(
        &self,
        schedule_id: mailbox_core::ScheduledSendId,
        attempt_id: uuid::Uuid,
    ) -> AppResult<bool> {
        self.conn.query_row(
            "SELECT EXISTS (
                SELECT 1 FROM scheduled_sends s
                JOIN compose_send_attempts a ON a.id = s.claim_attempt_id
                JOIN compose_send_recovery r ON r.attempt_id = a.id
                WHERE s.id = ?1 AND s.claim_attempt_id = ?2 AND s.status = 'sending' AND a.status = 'sending'
                  AND a.account_id = s.account_id AND a.draft_message_id = s.draft_message_id
                  AND r.request_fingerprint = 'scheduled:' || s.id
                  AND s.updated_at > datetime('now', ?3)
             )",
            (schedule_id.to_string(), attempt_id.to_string(), cutoff(CLAIM_MINUTES)),
            |row| row.get(0),
        ).map_err(|error| storage_error(&error))
    }

    /// 按当前认领时限恢复卡住的定时发送。
    ///
    /// # Errors
    ///
    /// 更新失败时返回存储错误。
    pub fn recover_stale_scheduled_sends(&self) -> AppResult<u32> {
        self.fail_stale_scheduled_sends(CLAIM_MINUTES)
    }

    /// 有持久证据的认领按其尝试状态恢复。无证据的旧认领保持待核实。
    /// 返回未归入已发送的恢复数。小于等于 0 表示立即回收全部发送中记录。
    ///
    /// # Errors
    ///
    /// 更新失败时返回存储错误，整轮状态不发生部分提交。
    pub fn fail_stale_scheduled_sends(&self, older_than_minutes: i64) -> AppResult<u32> {
        let modifier = (older_than_minutes > 0).then(|| cutoff(older_than_minutes));
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(|error| storage_error(&error))?;
        recover_accepted_claims(&tx, modifier.as_deref())?;
        quarantine_unsettled_claim_attempts(&tx, modifier.as_deref())?;
        let changed = recover_remaining_claims(&tx, modifier.as_deref())?;
        tx.commit().map_err(|error| storage_error(&error))?;
        u32::try_from(changed).map_err(|error| AppError::Storage {
            code: "SCHEDULED_SEND_STALE_COUNT".to_owned(),
            message: error.to_string(),
            retryable: false,
        })
    }
}

fn quarantine_unsettled_claim_attempts(
    tx: &rusqlite::Transaction<'_>,
    cutoff: Option<&str>,
) -> AppResult<()> {
    tx.execute(
        "UPDATE compose_send_attempts SET status = 'needs_verification',
            last_error = 'COMPOSE_INTERRUPTED', updated_at = CURRENT_TIMESTAMP
         WHERE status = 'sending' AND id IN (
             SELECT s.claim_attempt_id FROM scheduled_sends s
             JOIN compose_send_attempts a ON a.id = s.claim_attempt_id
             JOIN compose_send_recovery r ON r.attempt_id = a.id
             WHERE s.status = 'sending' AND (?1 IS NULL OR s.updated_at <= datetime('now', ?1))
               AND a.account_id = s.account_id AND a.draft_message_id = s.draft_message_id
               AND r.request_fingerprint = 'scheduled:' || s.id
         )",
        [cutoff],
    )
    .map_err(|error| storage_error(&error))?;
    Ok(())
}

fn recover_accepted_claims(tx: &rusqlite::Transaction<'_>, cutoff: Option<&str>) -> AppResult<()> {
    tx.execute(
        "WITH accepted AS MATERIALIZED (
             SELECT s.id, COALESCE(NULLIF(TRIM(s.remote_message_id), ''), (
                 SELECT a.remote_message_id FROM compose_send_attempts a
                 LEFT JOIN compose_send_recovery r ON r.attempt_id = a.id
                 WHERE a.draft_message_id = s.draft_message_id AND a.account_id = s.account_id
                   AND a.status = 'accepted' AND NULLIF(TRIM(a.remote_message_id), '') IS NOT NULL
                   AND CASE WHEN s.claim_attempt_id IS NOT NULL
                        THEN a.id = s.claim_attempt_id AND r.request_fingerprint = 'scheduled:' || s.id
                        ELSE r.request_fingerprint = 'scheduled:' || s.id OR (
                            r.attempt_id IS NULL AND NOT EXISTS (
                                SELECT 1 FROM scheduled_sends other WHERE other.draft_message_id = s.draft_message_id
                                  AND other.id <> s.id
                            )
                        ) END
                 ORDER BY a.created_at DESC LIMIT 1
             )) AS message_id
             FROM scheduled_sends s WHERE s.status = 'sending' AND (?1 IS NULL OR s.updated_at <= datetime('now', ?1))
         )
         UPDATE scheduled_sends SET status = 'sent', remote_message_id = accepted.message_id,
             last_error = NULL, updated_at = CURRENT_TIMESTAMP
         FROM accepted WHERE scheduled_sends.id = accepted.id AND accepted.message_id IS NOT NULL",
        [cutoff],
    ).map_err(|error| storage_error(&error))?;
    Ok(())
}

fn recover_remaining_claims(
    tx: &rusqlite::Transaction<'_>,
    cutoff: Option<&str>,
) -> AppResult<usize> {
    tx.execute(
        "WITH candidates AS MATERIALIZED (
             SELECT s.id, a.last_error,
                 CASE
                    WHEN s.claim_attempt_id IS NULL THEN 'needs_verification'
                    WHEN a.id IS NULL THEN 'pending'
                    WHEN a.account_id <> s.account_id OR a.draft_message_id IS NOT s.draft_message_id
                      OR r.request_fingerprint IS NOT ('scheduled:' || s.id) THEN 'needs_verification'
                    WHEN a.status = 'failed' AND a.last_error IN ('APP_LOCKED', 'SCHEDULED_ACCOUNT_BUSY') THEN 'pending'
                    WHEN a.status = 'failed' THEN 'failed'
                    ELSE 'needs_verification'
                 END AS next_status
             FROM scheduled_sends s
             LEFT JOIN compose_send_attempts a ON a.id = s.claim_attempt_id
             LEFT JOIN compose_send_recovery r ON r.attempt_id = a.id
             WHERE s.status = 'sending' AND (?1 IS NULL OR s.updated_at <= datetime('now', ?1))
         )
         UPDATE scheduled_sends SET status = candidates.next_status,
             last_error = CASE candidates.next_status WHEN 'pending' THEN NULL
                 ELSE COALESCE(candidates.last_error, 'COMPOSE_INTERRUPTED') END,
             claim_attempt_id = CASE WHEN candidates.next_status <> 'pending' THEN scheduled_sends.claim_attempt_id END,
             updated_at = CURRENT_TIMESTAMP
         FROM candidates WHERE scheduled_sends.id = candidates.id",
        [cutoff],
    ).map_err(|error| storage_error(&error))
}
