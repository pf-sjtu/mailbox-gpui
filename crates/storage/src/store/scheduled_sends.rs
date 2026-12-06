use crate::*;

#[path = "scheduled_claim.rs"]
mod claim;

const DRAFT_PROTECTED_BY_SCHEDULE: &str = "
    SELECT 1 FROM scheduled_sends guard WHERE guard.draft_message_id = m.id
      AND guard.status <> 'cancelled'
      AND (guard.status <> 'failed' OR NULLIF(TRIM(guard.remote_message_id), '') IS NOT NULL OR NOT (
          COALESCE(guard.last_error, '') GLOB 'preflight rejected: *'
          OR COALESCE(guard.last_error, '') GLOB 'draft rebuild failed: *'
          OR guard.last_error IS 'COMPOSE_MANUALLY_CONFIRMED_NOT_SENT'
          OR EXISTS (
              SELECT 1 FROM compose_send_attempts a
              JOIN compose_send_recovery r ON r.attempt_id = a.id
              WHERE r.request_fingerprint = 'scheduled:' || guard.id
                AND a.account_id = guard.account_id AND a.draft_message_id = guard.draft_message_id
                AND a.status = 'failed'
                AND (a.id = guard.claim_attempt_id OR
                     (guard.claim_attempt_id IS NULL AND a.last_error = guard.last_error
                      AND a.last_error NOT IN ('APP_LOCKED', 'SCHEDULED_ACCOUNT_BUSY')))
          )
      ))";

const DRAFT_PROTECTED_BY_SEND_ATTEMPT: &str = "
    SELECT 1 FROM compose_send_attempts attempt
    WHERE attempt.draft_message_id = m.id AND attempt.account_id = m.account_id
      AND attempt.status IN ('sending', 'needs_verification', 'accepted')";

/// 发件箱中的状态条目。
#[derive(Debug, serde::Serialize)]
pub struct ComposeOutboxEntry {
    /// 任务标识，仅用于受控操作。
    pub id: String,
    /// 条目类型。
    pub kind: String,
    /// 当前状态。
    pub status: String,
    /// 关联邮件主题（仍存在时）。
    pub subject: Option<String>,
    /// 离线操作类型。
    pub operation: Option<String>,
    /// 已知目标文件夹标识，供客户端查找展示标签。
    pub target_folder_id: Option<String>,
    /// 实际 RFC Message-ID，用于人工核对。
    pub message_id: Option<String>,
    /// 持久化错误原因。
    pub error: Option<String>,
    /// 排程时间或最近更新时间。
    pub epoch: i64,
    /// 已证实未发送且仍属于该账户和草稿文件夹的本地草稿。
    pub resumable_draft_id: Option<uuid::Uuid>,
    /// 关联本地邮件或草稿。
    #[serde(skip)]
    pub local_message_id: Option<String>,
    /// 关联邮件当前所在文件夹。
    #[serde(skip)]
    pub current_folder_id: Option<String>,
    /// 移动发起时的源文件夹。
    #[serde(skip)]
    pub source_folder_id: Option<String>,
    /// 写入和核对累计尝试次数。
    #[serde(skip)]
    pub attempts: u32,
    /// 最近核对时间。
    #[serde(skip)]
    pub verified_at: Option<i64>,
    /// 关联邮件的本地摘要。
    #[serde(skip)]
    pub preview: Option<String>,
    /// 最近的核对记录，按时间从旧到新排列。
    #[serde(skip)]
    pub verification_history: Vec<OutboxVerificationEntry>,
    /// 恢复快照的本地引用。
    #[serde(skip)]
    pub preview_snapshot_ref: Option<String>,
}

/// 一次只读核对的结果。
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct OutboxVerificationEntry {
    /// 核对时间。
    pub epoch: i64,
    /// 稳定的结果代码。
    pub code: String,
}

/// 已接受或待修复的发送记录。
pub struct ComposeRecoveryReceipt {
    /// 稳定的发送尝试 ID。
    pub id: uuid::Uuid,
    /// 发送账户。
    pub account_id: mailbox_core::AccountId,
    /// 可用于清理或恢复的草稿。
    pub draft_id: Option<mailbox_core::MessageId>,
    /// 已接受回执中的 Message-ID。
    pub remote_message_id: String,
    /// 本地后处理错误。
    pub last_error: Option<String>,
    /// 直发准备阶段持久化的发送快照。
    pub snapshot_ref: Option<String>,
    /// 起送时的草稿正文引用，用于防止清理已经改写的草稿。
    pub source_body_ref: Option<String>,
}

fn compose_recovery_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ComposeRecoveryReceipt> {
    let draft: Option<String> = row.get(2)?;
    Ok(ComposeRecoveryReceipt {
        id: parse_uuid_column(row, 0)?,
        account_id: parse_uuid_column(row, 1)?,
        draft_id: draft
            .as_deref()
            .map(uuid::Uuid::parse_str)
            .transpose()
            .map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    2,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })?,
        remote_message_id: row.get(3)?,
        last_error: row.get(4)?,
        snapshot_ref: row.get(5)?,
        source_body_ref: row.get(6)?,
    })
}

const COMPOSE_RECEIPT_SELECT: &str =
    "SELECT a.id, a.account_id, a.draft_message_id, a.remote_message_id, a.last_error,
            r.snapshot_ref, r.source_body_ref
     FROM compose_send_attempts a JOIN compose_send_recovery r ON r.attempt_id = a.id";

impl MailboxStore {
    /// 查询单账户最近的发信和离线写回状态，最多 100 条。
    ///
    /// # Errors
    ///
    /// 查询失败时返回错误。
    pub fn compose_outbox_entries(
        &self,
        account_id: mailbox_core::AccountId,
    ) -> AppResult<Vec<ComposeOutboxEntry>> {
        self.query_compose_outbox(account_id, false)
    }

    /// 列出仍在活动发件箱中的条目。
    ///
    /// # Errors
    /// 读取队列失败时返回存储错误。
    pub fn active_compose_outbox_entries(
        &self,
        account_id: mailbox_core::AccountId,
    ) -> AppResult<Vec<ComposeOutboxEntry>> {
        self.query_compose_outbox(account_id, true)
    }

    fn query_compose_outbox(
        &self,
        account_id: mailbox_core::AccountId,
        active_only: bool,
    ) -> AppResult<Vec<ComposeOutboxEntry>> {
        let mut statement = self.conn.prepare_cached(&format!(
            "SELECT * FROM (
                SELECT a.id, 'send' AS kind, a.status, m.subject, a.rfc_message_id,
                       a.last_error, CAST(strftime('%s', a.updated_at) AS INTEGER) AS epoch,
                       NULL AS operation, NULL AS target_folder, NULL AS resumable_draft_id,
                       m.id, m.folder_id, NULL, 0, NULL, m.snippet, NULL,
                       (SELECT r.snapshot_ref FROM compose_send_recovery r WHERE r.attempt_id=a.id)
                FROM compose_send_attempts a LEFT JOIN messages m
                  ON m.id = COALESCE(a.draft_message_id, a.id) AND m.account_id = a.account_id
                WHERE a.account_id = ?1
                  AND NOT (a.status='failed' AND COALESCE(a.last_error,'') IN ('APP_LOCKED','SCHEDULED_ACCOUNT_BUSY'))
                  AND (NOT ?2 OR (a.status IN ('sending','failed','needs_verification')
                  AND COALESCE(a.last_error,'') <> 'COMPOSE_MANUALLY_CONFIRMED_NOT_SENT'
                  AND NOT EXISTS (SELECT 1 FROM compose_send_recovery r
                    JOIN scheduled_sends scheduled ON r.request_fingerprint='scheduled:' || scheduled.id
                    WHERE r.attempt_id=a.id)))
                UNION ALL
                SELECT s.id, 'schedule', s.status, m.subject, s.remote_message_id,
                       s.last_error, s.scheduled_at_epoch_secs, NULL, NULL,
                       CASE WHEN s.status = 'failed' AND m.account_id = s.account_id
                                 AND f.account_id = s.account_id AND f.special_use = 'drafts'
                                 AND NULLIF(TRIM(m.body_ref), '') IS NOT NULL
                                 AND NOT EXISTS ({DRAFT_PROTECTED_BY_SCHEDULE})
                                 AND NOT EXISTS ({DRAFT_PROTECTED_BY_SEND_ATTEMPT}) THEN m.id END,
                       m.id, m.folder_id, NULL, 0, NULL, m.snippet, NULL, NULL
                FROM scheduled_sends s JOIN messages m ON m.id = s.draft_message_id
                LEFT JOIN folders f ON f.id = m.folder_id
                WHERE s.account_id = ?1 AND (NOT ?2 OR s.status NOT IN ('sent','cancelled'))
                UNION ALL
                SELECT o.id, 'writeback',
                       CASE WHEN o.requires_remote_verification = 1 OR o.status = 'failed_reconciliation'
                            THEN 'needs_verification' ELSE o.status END,
                       m.subject, NULL, o.last_error_json, CAST(strftime('%s', o.updated_at) AS INTEGER),
                       o.op_kind, f.id, NULL, m.id, m.folder_id,
                       CASE WHEN json_valid(o.payload_json) THEN json_extract(o.payload_json,'$.move_source_folder_id') END,
                       o.retry_count, CASE WHEN o.next_verification_at_epoch_secs > 86400
                           THEN o.next_verification_at_epoch_secs-86400 END, NULL,
                       CASE WHEN json_valid(o.payload_json) THEN json_extract(o.payload_json,'$.verification_history') END,
                       NULL
                FROM outbox_operations o
                LEFT JOIN messages m ON m.account_id = o.account_id AND m.id =
                  CASE WHEN json_valid(o.payload_json) THEN
                    COALESCE(json_extract(o.payload_json, '$.message_id'), json_extract(o.payload_json, '$.source_message_id')) END
                LEFT JOIN folders f ON f.account_id = o.account_id AND f.id =
                  CASE WHEN json_valid(o.payload_json) THEN json_extract(o.payload_json, '$.target_folder_id') END
                WHERE o.account_id = ?1 AND o.status <> 'done'
                  AND (NOT ?2 OR COALESCE(CASE WHEN json_valid(o.last_error_json)
                    THEN json_extract(o.last_error_json,'$.code') END,'') <> 'OUTBOX_MANUALLY_ABANDONED')
            ) ORDER BY CASE WHEN status IN ('needs_verification', 'sending', 'running', 'pending') THEN 0 ELSE 1 END,
                       epoch DESC, kind, id LIMIT CASE WHEN ?2 THEN -1 ELSE 100 END"
        )).map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map((account_id.to_string(), active_only), |row| {
                Ok(ComposeOutboxEntry {
                    id: row.get(0)?,
                    kind: row.get(1)?,
                    status: row.get(2)?,
                    subject: row.get(3)?,
                    message_id: row.get(4)?,
                    error: row.get(5)?,
                    epoch: row.get(6)?,
                    operation: row.get(7)?,
                    target_folder_id: row.get(8)?,
                    resumable_draft_id: row
                        .get::<_, Option<String>>(9)?
                        .map(|_| parse_uuid_column(row, 9))
                        .transpose()?,
                    local_message_id: row.get(10)?,
                    current_folder_id: row.get(11)?,
                    source_folder_id: row.get(12)?,
                    attempts: row.get(13)?,
                    verified_at: row.get(14)?,
                    preview: row.get(15)?,
                    verification_history: row
                        .get::<_, Option<String>>(16)?
                        .and_then(|raw| serde_json::from_str(&raw).ok())
                        .unwrap_or_default(),
                    preview_snapshot_ref: row.get(17)?,
                })
            })
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 人工核验有歧义的外发。确认未发送时结束该尝试，后续是否重发仍由用户决定。
    ///
    /// # Errors
    ///
    /// 条目已离开待核验状态或写入失败时返回错误。
    pub fn resolve_compose_attempt_manually(
        &self,
        id: uuid::Uuid,
        account_id: mailbox_core::AccountId,
        accepted: bool,
    ) -> AppResult<()> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(|error| storage_error(&error))?;
        let key = id.to_string();
        let account = account_id.to_string();
        let (status, schedule_status, reason) = if accepted {
            ("accepted", "sent", "COMPOSE_LOCAL_REPAIR_PENDING")
        } else {
            ("failed", "failed", "COMPOSE_MANUALLY_CONFIRMED_NOT_SENT")
        };
        let changed = tx.execute(
            "UPDATE compose_send_attempts SET status = ?1,
                remote_message_id = CASE WHEN ?2 THEN rfc_message_id END,
                last_error = CASE WHEN ?2 AND NOT EXISTS (
                    SELECT 1 FROM compose_send_recovery r WHERE r.attempt_id = ?4 AND r.snapshot_ref IS NOT NULL
                ) THEN NULL ELSE ?3 END,
                updated_at = CURRENT_TIMESTAMP
             WHERE id = ?4 AND account_id = ?5 AND status = 'needs_verification'",
            (status, accepted, reason, &key, &account),
        ).map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(AppError::validation(
                "COMPOSE_VERIFICATION_CONFLICT",
                "发送记录状态已变化",
            ));
        }
        tx.execute(
            "UPDATE compose_send_recovery SET receipt_acknowledged = 1 WHERE attempt_id = ?1",
            [&key],
        )
        .map_err(|error| storage_error(&error))?;
        // 旧尝试结论不能覆盖同一草稿的新认领。旧版仅用持久指纹或唯一、无歧义的链接。
        tx.execute(
            "UPDATE scheduled_sends AS s SET status = ?1, last_error = CASE WHEN ?2 THEN NULL ELSE ?3 END,
                 remote_message_id = (SELECT remote_message_id FROM compose_send_attempts WHERE id = ?4),
                 updated_at = CURRENT_TIMESTAMP
             WHERE s.account_id = ?5 AND s.status IN ('sending', 'needs_verification')
               AND NULLIF(TRIM(s.remote_message_id), '') IS NULL
               AND s.draft_message_id = (SELECT draft_message_id FROM compose_send_attempts WHERE id = ?4)
               AND (s.claim_attempt_id IS NULL OR s.claim_attempt_id = ?4)
               AND (
                 EXISTS (SELECT 1 FROM compose_send_recovery r
                         WHERE r.attempt_id = ?4 AND r.request_fingerprint = 'scheduled:' || s.id)
                 OR (s.claim_attempt_id IS NULL
                     AND NOT EXISTS (SELECT 1 FROM compose_send_recovery r WHERE r.attempt_id = ?4)
                     AND NOT EXISTS (SELECT 1 FROM scheduled_sends other
                         WHERE other.account_id = s.account_id AND other.draft_message_id = s.draft_message_id AND other.id <> s.id)
                     AND NOT EXISTS (SELECT 1 FROM compose_send_attempts other
                         WHERE other.account_id = s.account_id AND other.draft_message_id = s.draft_message_id AND other.id <> ?4))
               )
               AND (s.claim_attempt_id IS NOT NULL OR NOT EXISTS (
                   SELECT 1 FROM compose_send_attempts other
                   WHERE other.account_id = s.account_id AND other.draft_message_id = s.draft_message_id AND other.id <> ?4
                     AND other.status IN ('sending', 'needs_verification', 'accepted')
               ))",
            (schedule_status, accepted, reason, &key, &account),
        ).map_err(|error| storage_error(&error))?;
        tx.commit().map_err(|error| storage_error(&error))
    }

    /// 结束需要人工对账的离线操作。放弃时只停止写回，保留已有本地变更。
    ///
    /// # Errors
    ///
    /// 条目已离开待核验状态或写入失败时返回错误。
    pub fn resolve_outbox_writeback_manually(
        &self,
        id: uuid::Uuid,
        account_id: mailbox_core::AccountId,
        applied: bool,
    ) -> AppResult<()> {
        let status = if applied { "done" } else { "failed" };
        let reason = (!applied).then_some(r#"{"code":"OUTBOX_MANUALLY_ABANDONED"}"#);
        let changed = self.conn.execute(
            "UPDATE outbox_operations SET status = ?1, requires_remote_verification = 0,
                 next_verification_at_epoch_secs = 0, claim_owner = NULL, claimed_at_epoch_secs = NULL,
                 last_error_json = ?4, updated_at = CURRENT_TIMESTAMP
             WHERE id = ?2 AND account_id = ?3
               AND ((status = 'pending' AND requires_remote_verification = 1) OR status = 'failed_reconciliation')",
            (status, id.to_string(), account_id.to_string(), reason),
        ).map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(AppError::validation(
                "OUTBOX_VERIFICATION_CONFLICT",
                "离线操作状态已变化",
            ));
        }
        Ok(())
    }

    /// 按实际 Message-ID 查找同一 Sent 文件夹中已经存在的副本。
    ///
    /// # Errors
    ///
    /// 查询失败时返回错误。
    pub fn sent_copy_by_rfc_id(
        &self,
        account_id: mailbox_core::AccountId,
        folder_id: mailbox_core::FolderId,
        message_id: &str,
    ) -> AppResult<Option<mailbox_core::MessageId>> {
        let Some(normalized) = crate::store::threads_inbox::normalize_rfc_id_token(message_id)
        else {
            return Ok(None);
        };
        self.conn
            .query_row(
                "SELECT id FROM messages WHERE account_id = ?1 AND folder_id = ?2
             AND rfc_message_id = ?3 LIMIT 1",
                (account_id.to_string(), folder_id.to_string(), normalized),
                |row| parse_uuid_column(row, 0),
            )
            .optional()
            .map_err(|error| storage_error(&error))
    }

    /// 按稳定请求指纹启动发送。相同请求已接受但未签收时返回已持久化的旧回执。
    ///
    /// # Errors
    ///
    /// 另一次尝试仍在发送或待核验，或数据库写入失败时返回错误。
    #[allow(clippy::too_many_arguments)]
    pub fn begin_recoverable_compose_attempt(
        &self,
        id: uuid::Uuid,
        account_id: mailbox_core::AccountId,
        draft_id: Option<mailbox_core::MessageId>,
        message_id: &str,
        fingerprint: &str,
        snapshot_ref: Option<&str>,
        source_body_ref: Option<&str>,
        acknowledge_receipt: bool,
    ) -> AppResult<Option<ComposeRecoveryReceipt>> {
        self.begin_recoverable_compose_attempt_inner(
            id,
            account_id,
            draft_id,
            message_id,
            fingerprint,
            snapshot_ref,
            source_body_ref,
            acknowledge_receipt,
            None,
        )
    }

    /// 在确认排程认领仍有效的事务内登记发送尝试。
    ///
    /// # Errors
    ///
    /// 认领过期、被回收或写入失败时返回错误，调用方不得发信。
    pub fn begin_claimed_scheduled_send_attempt(
        &self,
        scheduled: &ScheduledSend,
        attempt_id: uuid::Uuid,
        message_id: &str,
        snapshot_ref: Option<&str>,
        source_body_ref: Option<&str>,
    ) -> AppResult<Option<ComposeRecoveryReceipt>> {
        self.begin_recoverable_compose_attempt_inner(
            attempt_id,
            scheduled.account_id,
            Some(scheduled.draft_message_id),
            message_id,
            &format!("scheduled:{}", scheduled.id),
            snapshot_ref,
            source_body_ref,
            true,
            Some(scheduled),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn begin_recoverable_compose_attempt_inner(
        &self,
        id: uuid::Uuid,
        account_id: mailbox_core::AccountId,
        draft_id: Option<mailbox_core::MessageId>,
        message_id: &str,
        fingerprint: &str,
        snapshot_ref: Option<&str>,
        source_body_ref: Option<&str>,
        acknowledge_receipt: bool,
        scheduled: Option<&ScheduledSend>,
    ) -> AppResult<Option<ComposeRecoveryReceipt>> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(|error| storage_error(&error))?;
        if let Some(scheduled) = scheduled {
            claim::renew_scheduled_claim(&tx, scheduled, id)?;
        }
        let receipt = self.find_duplicate_compose_attempt(account_id, fingerprint)?;
        if receipt.is_some() {
            return Ok(receipt);
        }
        self.begin_compose_attempt(id, account_id, draft_id, message_id)?;
        tx.execute(
            "INSERT INTO compose_send_recovery
                 (attempt_id, request_fingerprint, snapshot_ref, source_body_ref, receipt_acknowledged)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            (id.to_string(), fingerprint, snapshot_ref, source_body_ref, acknowledge_receipt),
        ).map_err(|error| storage_error(&error))?;
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(None)
    }

    /// 读取同一指纹的未签收回执，或报告该请求已有尚未核验的尝试。
    ///
    /// # Errors
    ///
    /// 请求待核验或查询失败时返回错误。
    pub fn find_duplicate_compose_attempt(
        &self,
        account_id: mailbox_core::AccountId,
        fingerprint: &str,
    ) -> AppResult<Option<ComposeRecoveryReceipt>> {
        let account_key = account_id.to_string();
        let blocked: bool = self.conn.query_row(
            "SELECT EXISTS (
                 SELECT 1 FROM compose_send_attempts a
                 JOIN compose_send_recovery r ON r.attempt_id = a.id
                 WHERE a.account_id = ?1 AND r.request_fingerprint = ?2
                   AND (a.status IN ('sending', 'needs_verification') OR
                        (r.request_fingerprint GLOB 'rule:*' AND a.last_error = 'COMPOSE_MANUALLY_CONFIRMED_NOT_SENT'))
             )",
            (&account_key, fingerprint),
            |row| row.get(0),
        ).map_err(|error| storage_error(&error))?;
        if blocked {
            return Err(AppError::validation(
                "COMPOSE_OUTCOME_UNKNOWN",
                "相同内容已有待核验的发送记录，请先检查已发送邮件",
            ));
        }
        self.conn
            .query_row(
                &format!(
                    "{COMPOSE_RECEIPT_SELECT}
                WHERE a.account_id = ?1 AND r.request_fingerprint = ?2
                  AND a.status = 'accepted'
                  AND (r.receipt_acknowledged = 0 OR r.request_fingerprint GLOB 'rule:*')
                ORDER BY a.rowid DESC LIMIT 1"
                ),
                (&account_key, fingerprint),
                compose_recovery_from_row,
            )
            .optional()
            .map_err(|error| storage_error(&error))
    }

    /// 签收直发成功回执，允许新撰写重复使用同一内容。
    ///
    /// # Errors
    ///
    /// 写入失败时返回错误。
    pub fn acknowledge_compose_receipt(&self, id: uuid::Uuid) -> AppResult<()> {
        self.conn.execute(
            "UPDATE compose_send_recovery SET receipt_acknowledged = 1 WHERE attempt_id = ?1
             AND EXISTS (SELECT 1 FROM compose_send_attempts WHERE id = ?1 AND status = 'accepted')",
            [id.to_string()],
        ).map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 读取明确已接受且尚有本地后处理的发送记录。
    ///
    /// # Errors
    ///
    /// 查询失败时返回错误。
    pub fn list_compose_repairs(&self, limit: u32) -> AppResult<Vec<ComposeRecoveryReceipt>> {
        let mut statement = self.conn.prepare_cached(&format!(
            "{COMPOSE_RECEIPT_SELECT}
             WHERE a.status = 'accepted' AND a.remote_message_id IS NOT NULL AND a.last_error IS NOT NULL
               AND a.last_error <> 'COMPOSE_DRAFT_CLEANUP_PENDING'
               AND r.snapshot_ref IS NOT NULL
               AND a.updated_at <= datetime('now', '-1 minute')
             ORDER BY a.updated_at, a.rowid LIMIT ?1"
        )).map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([limit], compose_recovery_from_row)
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 释放成功后处理或确定未发送的快照，供正常孤儿文件回收清理。
    ///
    /// # Errors
    ///
    /// 查询或更新失败时返回错误。
    pub fn release_compose_recovery_snapshot(&self, id: uuid::Uuid) -> AppResult<Option<String>> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(|error| storage_error(&error))?;
        let key = id.to_string();
        let reference: Option<String> = tx
            .query_row(
                "SELECT r.snapshot_ref FROM compose_send_recovery r
             JOIN compose_send_attempts a ON a.id = r.attempt_id
             WHERE a.id = ?1 AND r.snapshot_ref IS NOT NULL
               AND (a.status = 'failed' OR (a.status = 'accepted'
                    AND (a.last_error IS NULL OR a.last_error = 'COMPOSE_DRAFT_CLEANUP_PENDING')))",
                [&key],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| storage_error(&error))?;
        if reference.is_some() {
            tx.execute(
                "UPDATE compose_send_recovery SET snapshot_ref = NULL WHERE attempt_id = ?1",
                [&key],
            )
            .map_err(|error| storage_error(&error))?;
        }
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(reference)
    }

    /// 在 SMTP/EWS 发信前持久化实际 Message-ID。
    ///
    /// # Errors
    ///
    /// 写入失败，或草稿已接受、仍在发送或待核验时返回错误。
    pub fn begin_compose_attempt(
        &self,
        id: uuid::Uuid,
        account_id: mailbox_core::AccountId,
        draft_id: Option<mailbox_core::MessageId>,
        message_id: &str,
    ) -> AppResult<()> {
        let changed = self.conn.execute(
            "INSERT INTO compose_send_attempts (id, account_id, draft_message_id, rfc_message_id, status)
             SELECT ?1, ?2, ?3, ?4, 'sending'
             WHERE NOT EXISTS (
                 SELECT 1 FROM compose_send_attempts
                 WHERE account_id = ?2 AND draft_message_id = ?3
                   AND status IN ('sending', 'needs_verification', 'accepted')
             )",
            (id.to_string(), account_id.to_string(), draft_id.map(|id| id.to_string()), message_id),
        ).map_err(|error| storage_error(&error))?;
        if changed > 0 {
            return Ok(());
        }
        Err(AppError::validation(
            "COMPOSE_OUTCOME_UNKNOWN",
            "此草稿已有发送记录，请先核对已发送邮件",
        ))
    }

    /// 记录服务端发送结果。
    ///
    /// # Errors
    ///
    /// 写入失败或发送记录的当前状态已变化时返回错误。
    pub fn finish_compose_attempt(
        &self,
        id: uuid::Uuid,
        remote_message_id: Option<&str>,
        failure: Option<(&str, bool)>,
    ) -> AppResult<()> {
        let (status, last_error) = match failure {
            Some((error, true)) => ("needs_verification", Some(error)),
            Some((error, false)) => ("failed", Some(error)),
            None => ("accepted", Some("COMPOSE_LOCAL_REPAIR_PENDING")),
        };
        let changed = self.conn.execute(
            "UPDATE compose_send_attempts
             SET status = ?1, remote_message_id = ?2, last_error = ?3, updated_at = CURRENT_TIMESTAMP
             WHERE id = ?4 AND status = 'sending'",
            (status, remote_message_id, last_error, id.to_string()),
        ).map_err(|error| storage_error(&error))?;
        if changed > 0 {
            return Ok(());
        }
        Err(AppError::validation(
            "COMPOSE_ATTEMPT_MISSING",
            "找不到正在发送的记录",
        ))
    }

    /// 记录本地后处理失败，保留服务端接受状态。
    ///
    /// # Errors
    ///
    /// 写入失败时返回错误。
    pub fn record_compose_local_repairs(
        &self,
        id: uuid::Uuid,
        error: Option<&str>,
    ) -> AppResult<()> {
        self.conn.execute(
            "UPDATE compose_send_attempts
             SET last_error = ?1, updated_at = CURRENT_TIMESTAMP WHERE id = ?2 AND status = 'accepted'",
            (error, id.to_string()),
        ).map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 将长期未完成的发送尝试转为待核验。
    ///
    /// # Errors
    ///
    /// 更新失败时返回错误。
    pub fn quarantine_stale_compose_attempts(&self) -> AppResult<()> {
        self.conn.execute(
            "UPDATE compose_send_attempts
             SET status = 'needs_verification', last_error = 'COMPOSE_INTERRUPTED', updated_at = CURRENT_TIMESTAMP
             WHERE status = 'sending' AND updated_at <= datetime('now', '-30 minutes')",
            [],
        ).map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 仅在草稿版本未变化时切换正文引用。
    ///
    /// # Errors
    ///
    /// 更新失败时返回错误。
    pub fn swap_compose_body_ref(
        &self,
        id: mailbox_core::MessageId,
        old: &str,
        new: &str,
    ) -> AppResult<bool> {
        self.conn
            .execute(
                "UPDATE messages SET body_ref = ?1 WHERE id = ?2 AND body_ref = ?3",
                (new, id.to_string(), old),
            )
            .map(|changed| changed > 0)
            .map_err(|error| storage_error(&error))
    }

    /// 原子提交已准备好的撰写快照、全文索引和可选的同步/定时意图。
    /// 返回被替换的 blob 引用和实际入队的同步操作。外层 `expected_body_ref`
    /// 在更新草稿时存在，内层值是开始准备快照时读到的可空正文引用。
    /// 如由现有草稿创建排程，`schedule_source_draft_id` 在同一事务中复核。
    ///
    /// # Errors
    ///
    /// 当前草稿版本变化、正文/索引或意图写入失败时回滚事务并返回错误。
    #[allow(clippy::too_many_arguments, clippy::option_option)]
    pub fn commit_compose_snapshot(
        &self,
        message: &MessageEnvelope,
        expected_body_ref: Option<Option<&str>>,
        body_ref: &str,
        attachments: &[(AttachmentMetadata, u64)],
        document: &SearchDocument<'_>,
        append: Option<&OutboxOperation>,
        scheduled: Option<&ScheduledSend>,
        schedule_source_draft_id: Option<mailbox_core::MessageId>,
    ) -> AppResult<(Vec<String>, Option<mailbox_core::OutboxOperationId>)> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(|error| storage_error(&error))?;
        if let Some(id) = schedule_source_draft_id
            && self.draft_edit_is_blocked(id)?
        {
            return Err(AppError::validation(
                "COMPOSE_DRAFT_UNAVAILABLE",
                "该草稿已有正在发送或待核实的记录，请先检查发件箱",
            ));
        }
        let stale = if let Some(expected) = expected_body_ref {
            let current: Option<Option<String>> = tx
                .query_row(
                    "SELECT body_ref FROM messages WHERE id = ?1 AND account_id = ?2 AND folder_id = ?3",
                    (
                        message.id.to_string(),
                        message.account_id.to_string(),
                        message.folder_id.to_string(),
                    ),
                    |row| row.get(0),
                )
                .optional()
                .map_err(|error| storage_error(&error))?;
            if current.as_ref().map(Option::as_deref) != Some(expected) {
                return Err(AppError::validation(
                    "DRAFT_VERSION_CHANGED",
                    "草稿已发生变化，请重试保存",
                ));
            }
            let stale = self.message_blob_refs(message.id)?;
            self.update_draft_envelope(message)?;
            self.delete_message_attachments(message.id)?;
            stale
        } else {
            Self::insert_message_envelope_in_tx(&tx, message, false)?;
            Vec::new()
        };
        self.set_message_body_ref(message.id, body_ref)?;
        for (attachment, size) in attachments {
            self.insert_attachment_metadata(
                message.id,
                &attachment.filename,
                &attachment.mime_type,
                &attachment.blob_ref,
                false,
                None,
                *size,
            )?;
        }
        Self::index_message_document_in_tx(&tx, document)?;
        if let Some(scheduled) = scheduled {
            self.insert_scheduled_send(scheduled)?;
        }
        let mut queued = None;
        if let Some(operation) = append {
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS(
                        SELECT 1 FROM outbox_operations
                        WHERE account_id = ?1 AND op_kind = ?2 AND status = 'pending'
                          AND CASE WHEN json_valid(payload_json)
                              THEN json_extract(payload_json, '$.message_id') = ?3 END
                    )",
                    (
                        message.account_id.to_string(),
                        operation.kind.as_str(),
                        message.id.to_string(),
                    ),
                    |row| row.get(0),
                )
                .map_err(|error| storage_error(&error))?;
            if !exists {
                crate::store::outbox::insert_outbox_operation_in_tx(&tx, operation)?;
                queued = Some(operation.id);
            }
        }
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok((stale, queued))
    }

    /// 写入定时发送记录。
    ///
    /// # Errors
    ///
    /// 当账户、草稿消息不存在或写入失败时返回错误。
    pub fn insert_scheduled_send(&self, scheduled_send: &ScheduledSend) -> AppResult<()> {
        self.conn
            .execute(
                "
                INSERT INTO scheduled_sends (
                    id, account_id, draft_message_id, scheduled_at_epoch_secs, status
                )
                VALUES (?1, ?2, ?3, ?4, ?5)
                ",
                (
                    scheduled_send.id.to_string(),
                    scheduled_send.account_id.to_string(),
                    scheduled_send.draft_message_id.to_string(),
                    scheduled_send.scheduled_at_epoch_secs,
                    scheduled_send.status.as_str(),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 查询已到点、仍待发送的定时任务。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn list_due_scheduled_sends(
        &self,
        now_epoch_secs: i64,
        limit: u32,
    ) -> AppResult<Vec<ScheduledSend>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT id, account_id, draft_message_id, scheduled_at_epoch_secs, status, remote_message_id, last_error
                FROM scheduled_sends
                WHERE status = 'pending'
                  AND scheduled_at_epoch_secs <= ?1
                ORDER BY scheduled_at_epoch_secs, created_at, rowid
                LIMIT ?2
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map((now_epoch_secs, i64::from(limit)), scheduled_send_from_row)
            .map_err(|error| storage_error(&error))?;

        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 更新定时发送任务终态并记录失败原因（成功时清空 `last_error`）。
    ///
    /// # Errors
    ///
    /// 当任务不存在或更新失败时返回错误。
    pub fn update_scheduled_send_status(
        &self,
        scheduled_send_id: mailbox_core::ScheduledSendId,
        status: mailbox_core::ScheduledSendStatus,
        last_error: Option<&str>,
    ) -> AppResult<()> {
        self.update_scheduled_send_status_inner(scheduled_send_id, None, status, last_error)
    }

    /// 只允许本轮认领者记录失败或待核实状态。
    ///
    /// # Errors
    ///
    /// 认领失效或写入失败时返回错误。
    pub fn update_claimed_scheduled_send_status(
        &self,
        scheduled_send_id: mailbox_core::ScheduledSendId,
        attempt_id: uuid::Uuid,
        status: mailbox_core::ScheduledSendStatus,
        last_error: Option<&str>,
    ) -> AppResult<()> {
        self.update_scheduled_send_status_inner(
            scheduled_send_id,
            Some(attempt_id),
            status,
            last_error,
        )
    }

    fn update_scheduled_send_status_inner(
        &self,
        scheduled_send_id: mailbox_core::ScheduledSendId,
        attempt_id: Option<uuid::Uuid>,
        status: mailbox_core::ScheduledSendStatus,
        last_error: Option<&str>,
    ) -> AppResult<()> {
        let from_status = match status {
            mailbox_core::ScheduledSendStatus::Sent
            | mailbox_core::ScheduledSendStatus::Failed
            | mailbox_core::ScheduledSendStatus::NeedsVerification => "sending",
            mailbox_core::ScheduledSendStatus::Pending
            | mailbox_core::ScheduledSendStatus::Sending
            | mailbox_core::ScheduledSendStatus::Cancelled => {
                return Err(AppError::validation(
                    "SCHEDULED_SEND_STATUS_TRANSITION",
                    "use claim/cancel/release helpers for non-terminal scheduled send updates",
                ));
            }
        };
        let changed = self
            .conn
            .execute(
                "
                UPDATE scheduled_sends
                SET status = ?1,
                    last_error = ?2,
                    updated_at = CURRENT_TIMESTAMP
                WHERE id = ?3 AND status = ?4 AND claim_attempt_id IS ?5
                ",
                (
                    status.as_str(),
                    last_error,
                    scheduled_send_id.to_string(),
                    from_status,
                    attempt_id.map(|id| id.to_string()),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            let exists: bool = self
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM scheduled_sends WHERE id = ?1)",
                    [scheduled_send_id.to_string()],
                    |row| row.get(0),
                )
                .map_err(|error| storage_error(&error))?;
            if exists {
                return Err(AppError::validation(
                    "SCHEDULED_SEND_STATUS_CONFLICT",
                    "scheduled send is no longer in sending state",
                ));
            }
            return Err(scheduled_send_not_found(scheduled_send_id));
        }
        Ok(())
    }

    /// 原子认领到期任务：`pending` → `sending`。并发/重复扫描时返回 `false`。
    ///
    /// # Errors
    ///
    /// 当更新失败时返回错误。
    pub fn claim_scheduled_send(
        &self,
        scheduled_send_id: mailbox_core::ScheduledSendId,
    ) -> AppResult<bool> {
        let changed = self
            .conn
            .execute(
                "
                UPDATE scheduled_sends
                SET status = 'sending',
                    updated_at = CURRENT_TIMESTAMP
                WHERE id = ?1 AND status = 'pending'
                ",
                [scheduled_send_id.to_string()],
            )
            .map_err(|error| storage_error(&error))?;
        Ok(changed > 0)
    }

    /// 原子认领扫描到的到期排程。改期后，旧扫描结果不再能认领。
    ///
    /// # Errors
    ///
    /// 更新失败时返回错误。
    pub fn claim_due_scheduled_send(
        &self,
        id: mailbox_core::ScheduledSendId,
        observed_epoch: i64,
        now: i64,
    ) -> AppResult<bool> {
        self.claim_due_scheduled_send_inner(id, observed_epoch, now, None)
    }

    /// 持久记录本轮专属的发送尝试 ID。
    ///
    /// # Errors
    ///
    /// 更新失败时返回存储错误。
    pub fn claim_due_scheduled_send_with_attempt(
        &self,
        id: mailbox_core::ScheduledSendId,
        observed_epoch: i64,
        now: i64,
        attempt_id: uuid::Uuid,
    ) -> AppResult<bool> {
        self.claim_due_scheduled_send_inner(id, observed_epoch, now, Some(attempt_id))
    }

    fn claim_due_scheduled_send_inner(
        &self,
        id: mailbox_core::ScheduledSendId,
        observed_epoch: i64,
        now: i64,
        attempt_id: Option<uuid::Uuid>,
    ) -> AppResult<bool> {
        let changed = self
            .conn
            .execute(
                "UPDATE scheduled_sends SET status = 'sending', updated_at = CURRENT_TIMESTAMP, claim_attempt_id = ?4
             WHERE id = ?1 AND status = 'pending'
               AND scheduled_at_epoch_secs = ?2 AND scheduled_at_epoch_secs <= ?3",
                (id.to_string(), observed_epoch, now, attempt_id.map(|id| id.to_string())),
            )
            .map_err(|error| storage_error(&error))?;
        Ok(changed > 0)
    }

    /// SMTP/EWS 已接受后立刻记下远端 Message-ID，避免崩溃回收把已发送任务标成失败。
    ///
    /// # Errors
    ///
    /// 当更新失败时返回错误。
    pub fn record_scheduled_send_remote_id(
        &self,
        scheduled_send_id: mailbox_core::ScheduledSendId,
        remote_message_id: &str,
    ) -> AppResult<bool> {
        let changed = self
            .conn
            .execute(
                "
                UPDATE scheduled_sends
                SET remote_message_id = ?1,
                    updated_at = CURRENT_TIMESTAMP
                WHERE id = ?2 AND status = 'sending' AND claim_attempt_id IS NULL
                ",
                (remote_message_id, scheduled_send_id.to_string()),
            )
            .map_err(|error| storage_error(&error))?;
        Ok(changed > 0)
    }

    /// 同时提交定时发送回执与接受状态。
    ///
    /// # Errors
    ///
    /// 写入失败，或定时任务已离开发送中状态时返回错误。
    pub fn finish_scheduled_send_accepted(
        &self,
        id: mailbox_core::ScheduledSendId,
        message_id: &str,
    ) -> AppResult<()> {
        self.finish_scheduled_send_accepted_inner(id, None, message_id)
    }

    /// 只允许该认领的拥有者提交接受回执。
    ///
    /// # Errors
    ///
    /// 认领已失效或更新失败时返回错误。
    pub fn finish_claimed_scheduled_send_accepted(
        &self,
        id: mailbox_core::ScheduledSendId,
        attempt_id: uuid::Uuid,
        message_id: &str,
    ) -> AppResult<()> {
        self.finish_scheduled_send_accepted_inner(id, Some(attempt_id), message_id)
    }

    fn finish_scheduled_send_accepted_inner(
        &self,
        id: mailbox_core::ScheduledSendId,
        attempt_id: Option<uuid::Uuid>,
        message_id: &str,
    ) -> AppResult<()> {
        let changed = self.conn
            .execute(
                "UPDATE scheduled_sends
                 SET status = 'sent', remote_message_id = ?1, last_error = NULL, updated_at = CURRENT_TIMESTAMP
                 WHERE id = ?2 AND status = 'sending' AND claim_attempt_id IS ?3",
                (message_id, id.to_string(), attempt_id.map(|id| id.to_string())),
            )
            .map_err(|error| storage_error(&error))?;
        if changed > 0 {
            return Ok(());
        }
        Err(scheduled_send_not_found(id))
    }

    /// 读取一条定时发送任务。
    ///
    /// # Errors
    ///
    /// 当任务不存在或查询失败时返回错误。
    pub fn scheduled_send(
        &self,
        scheduled_send_id: mailbox_core::ScheduledSendId,
    ) -> AppResult<ScheduledSend> {
        self.conn
            .query_row(
                "
                SELECT id, account_id, draft_message_id, scheduled_at_epoch_secs, status, remote_message_id, last_error
                FROM scheduled_sends
                WHERE id = ?1
                ",
                [scheduled_send_id.to_string()],
                scheduled_send_from_row,
            )
            .map_err(|error| {
                if matches!(error, rusqlite::Error::QueryReturnedNoRows) {
                    scheduled_send_not_found(scheduled_send_id)
                } else {
                    storage_error(&error)
                }
            })
    }

    /// 将未完成的 `sending` 认领放回 `pending`（锁定中断，尚未真正发信）。
    ///
    /// # Errors
    ///
    /// 当更新失败时返回错误。
    pub fn release_scheduled_send_claim(
        &self,
        scheduled_send_id: mailbox_core::ScheduledSendId,
    ) -> AppResult<bool> {
        self.release_scheduled_send_claim_inner(scheduled_send_id, None)
    }

    /// 只释放本轮认领，保留其他进程的认领。
    ///
    /// # Errors
    ///
    /// 更新失败时返回存储错误。
    pub fn release_claimed_scheduled_send(
        &self,
        scheduled_send_id: mailbox_core::ScheduledSendId,
        attempt_id: uuid::Uuid,
    ) -> AppResult<bool> {
        self.release_scheduled_send_claim_inner(scheduled_send_id, Some(attempt_id))
    }

    fn release_scheduled_send_claim_inner(
        &self,
        scheduled_send_id: mailbox_core::ScheduledSendId,
        attempt_id: Option<uuid::Uuid>,
    ) -> AppResult<bool> {
        let changed = self
            .conn
            .execute(
                "
                UPDATE scheduled_sends
                SET status = 'pending',
                    updated_at = CURRENT_TIMESTAMP, claim_attempt_id = NULL
                WHERE id = ?1 AND status = 'sending' AND claim_attempt_id IS ?2
                ",
                (
                    scheduled_send_id.to_string(),
                    attempt_id.map(|id| id.to_string()),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        Ok(changed > 0)
    }

    /// 按账户列出定时发送任务（诊断/只读展示），最近的排期在前。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn list_scheduled_sends(
        &self,
        account_id: mailbox_core::AccountId,
    ) -> AppResult<Vec<ScheduledSend>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT id, account_id, draft_message_id, scheduled_at_epoch_secs, status, remote_message_id, last_error
                FROM scheduled_sends
                WHERE account_id = ?1
                ORDER BY scheduled_at_epoch_secs DESC, rowid DESC
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([account_id.to_string()], scheduled_send_from_row)
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 取消一个定时发送任务。
    ///
    /// # Errors
    ///
    /// 当任务不存在或更新失败时返回错误。
    pub fn cancel_scheduled_send(
        &self,
        scheduled_send_id: mailbox_core::ScheduledSendId,
    ) -> AppResult<()> {
        let changed = self
            .conn
            .execute(
                "
                UPDATE scheduled_sends
                SET status = 'cancelled',
                    updated_at = CURRENT_TIMESTAMP
                WHERE id = ?1 AND status = 'pending'
                ",
                [scheduled_send_id.to_string()],
            )
            .map_err(|error| storage_error(&error))?;
        if changed > 0 {
            return Ok(());
        }
        let exists: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM scheduled_sends WHERE id = ?1)",
                [scheduled_send_id.to_string()],
                |row| row.get(0),
            )
            .map_err(|error| storage_error(&error))?;
        if exists {
            return Err(AppError::validation(
                "SCHEDULED_SEND_NOT_CANCELLABLE",
                "scheduled send can only be cancelled while pending",
            ));
        }
        Err(scheduled_send_not_found(scheduled_send_id))
    }

    /// 只允许尚未认领的排程改到未来的时间。
    ///
    /// # Errors
    ///
    /// 时间无效、任务已被认领或数据库写入失败时返回错误。
    pub fn reschedule_pending_send(
        &self,
        account_id: mailbox_core::AccountId,
        id: mailbox_core::ScheduledSendId,
        next_epoch: i64,
    ) -> AppResult<()> {
        let changed = self.conn.execute(
            "UPDATE scheduled_sends SET scheduled_at_epoch_secs = ?1, updated_at = CURRENT_TIMESTAMP
             WHERE id = ?2 AND account_id = ?3 AND status = 'pending'
               AND ?1 > CAST(strftime('%s', 'now') AS INTEGER)",
            (next_epoch, id.to_string(), account_id.to_string()),
        ).map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(AppError::validation(
                "SCHEDULE_CONFLICT",
                "任务已开始、已移除，或时间不在未来",
            ));
        }
        Ok(())
    }

    /// 按草稿 ID 查询最近一条 `pending` 定时发送任务（用于撤回发送 / Undo Send 查找）。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回 `AppError::Storage`。
    pub fn pending_scheduled_send_for_draft(
        &self,
        draft_message_id: mailbox_core::MessageId,
    ) -> AppResult<Option<ScheduledSend>> {
        self.conn
            .query_row(
                "
                SELECT id, account_id, draft_message_id, scheduled_at_epoch_secs, status, remote_message_id, last_error
                FROM scheduled_sends
                WHERE draft_message_id = ?1 AND status = 'pending'
                ORDER BY scheduled_at_epoch_secs DESC
                LIMIT 1
                ",
                [draft_message_id.to_string()],
                scheduled_send_from_row,
            )
            .optional()
            .map_err(|error| storage_error(&error))
    }

    /// 检查草稿正文是否已由定时发送创建时准备（包括已加签名）。
    ///
    /// # Errors
    ///
    /// 查询失败时返回存储错误。
    pub fn draft_has_scheduled_snapshot(
        &self,
        draft_message_id: mailbox_core::MessageId,
    ) -> AppResult<bool> {
        self.conn
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM scheduled_sends WHERE draft_message_id = ?1)",
                [draft_message_id.to_string()],
                |row| row.get(0),
            )
            .map_err(|error| storage_error(&error))
    }

    /// 排程或发送仍在运行、需要核实或已被接受时，阻止再次编辑和重复排程。
    ///
    /// # Errors
    ///
    /// 查询失败时返回存储错误。
    pub fn draft_edit_is_blocked(
        &self,
        draft_message_id: mailbox_core::MessageId,
    ) -> AppResult<bool> {
        self.conn.query_row(
            &format!("SELECT EXISTS (SELECT 1 FROM messages m WHERE m.id = ?1
                AND (EXISTS ({DRAFT_PROTECTED_BY_SCHEDULE}) OR EXISTS ({DRAFT_PROTECTED_BY_SEND_ATTEMPT})))"),
            [draft_message_id.to_string()],
            |row| row.get(0),
        ).map_err(|error| storage_error(&error))
    }

    /// 排程未结束或发送结果不明时，保护草稿不被重新编辑和发送。
    /// 旧版曾将中断或不明确的发送失败存为 `failed`，故只放行有未发送依据的记录。
    ///
    /// # Errors
    ///
    /// 查询失败时返回存储错误。
    pub fn draft_owned_by_scheduled_send(
        &self,
        draft_message_id: mailbox_core::MessageId,
    ) -> AppResult<bool> {
        self.conn
            .query_row(
                &format!("SELECT EXISTS ({DRAFT_PROTECTED_BY_SCHEDULE}) FROM (SELECT ?1 AS id) m"),
                [draft_message_id.to_string()],
                |row| row.get(0),
            )
            .map_err(|error| storage_error(&error))
    }
}
