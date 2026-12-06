//! 多级收件箱分类持久化、规则前通知抑制与 Snooze 延后/恢复存储操作。

use mailbox_core::{
    CategoryBucket, CategorySource, ClassificationResult, L0ClassifyRecord,
    StoredClassificationState, SubKind, merge_classification,
};

use crate::*;

impl MailboxStore {
    /// 读取指定账户近期需要执行 L0 分类的邮件上下文（含 VIP、已知联系人与同线程回复标记）。
    ///
    /// # Errors
    ///
    /// 当数据库查询失败时返回 `AppError::Storage`。
    pub fn list_recent_messages_for_l0(
        &self,
        account_id: mailbox_core::AccountId,
        limit: u32,
    ) -> AppResult<Vec<L0ClassifyRecord>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT
                    m.id,
                    m.from_address,
                    m.from_display_name,
                    m.subject,
                    m.snippet,
                    m.in_reply_to,
                    m.references_ids,
                    CASE WHEN m.thread_id IS NOT NULL AND EXISTS (
                        SELECT 1 FROM messages mr
                        JOIN folders fr ON fr.id = mr.folder_id
                        WHERE mr.thread_id = m.thread_id
                          AND mr.id <> m.id
                          AND (fr.special_use = 'sent' OR LOWER(mr.from_address) = LOWER(a.email))
                    ) THEN 1 ELSE 0 END AS has_user_replied,
                    CASE WHEN EXISTS (
                        SELECT 1 FROM contacts c
                        JOIN contact_emails ce ON ce.contact_id = c.id
                        WHERE c.account_id = m.account_id
                          AND c.is_deleted = 0
                          AND c.vip = 1
                          AND ce.normalized_address = LOWER(TRIM(m.from_address))
                    ) THEN 1 ELSE 0 END AS is_vip,
                    CASE WHEN EXISTS (
                        SELECT 1 FROM contacts c
                        JOIN contact_emails ce ON ce.contact_id = c.id
                        WHERE c.account_id = m.account_id
                          AND c.is_deleted = 0
                          AND ce.normalized_address = LOWER(TRIM(m.from_address))
                    ) THEN 1 ELSE 0 END AS is_known_contact,
                    m.has_attachment,
                    m.body_ref
                FROM messages m
                JOIN accounts a ON a.id = m.account_id
                JOIN folders f ON f.id = m.folder_id
                WHERE m.account_id = ?1
                  AND m.category_override IS NULL
                  AND (m.category_bucket IS NULL OR m.category_source IS NULL)
                  AND (f.special_use IS NULL OR f.special_use NOT IN ('trash', 'junk', 'drafts'))
                ORDER BY COALESCE(m.date_epoch, 0) DESC
                LIMIT ?2
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map((account_id.to_string(), i64::from(limit)), |row| {
                Ok(L0ClassifyRecord {
                    message_id: parse_uuid_column(row, 0)?,
                    from_address: row.get(1)?,
                    from_display_name: row.get(2)?,
                    subject: row.get(3)?,
                    snippet: row.get(4)?,
                    in_reply_to: row.get(5)?,
                    references_ids: row.get(6)?,
                    has_user_replied_in_thread: row.get::<_, i64>(7)? != 0,
                    is_vip: row.get::<_, i64>(8)? != 0,
                    is_known_contact: row.get::<_, i64>(9)? != 0,
                    has_attachment: row.get::<_, i64>(10)? != 0,
                    body_ref: row.get(11)?,
                })
            })
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 合并 L0/L1/L2/User 分类建议到 `messages`（并同步到已有 `message_ai_summaries` 行）。
    ///
    /// 若 `messages.category_override IS NOT NULL` 且来源非 `User`，绝不改写 `category_bucket`。
    /// 返回是否实际更新了 `category_bucket`。
    ///
    /// # Errors
    ///
    /// 当邮件不存在或 SQL 失败时返回错误。
    pub fn merge_message_classification(
        &self,
        message_id: mailbox_core::MessageId,
        bucket: CategoryBucket,
        sub_kind: Option<SubKind>,
        extracted_code: Option<&str>,
        source: CategorySource,
        hard_priority: bool,
    ) -> AppResult<bool> {
        let state = self
            .conn
            .query_row(
                "SELECT category_bucket, sub_kind, category_source, category_override, extracted_code
                 FROM messages WHERE id = ?1",
                [message_id.to_string()],
                |row| {
                    Ok(StoredClassificationState {
                        category_bucket: row.get(0)?,
                        sub_kind: row.get(1)?,
                        category_source: row.get(2)?,
                        category_override: row.get(3)?,
                        extracted_code: row.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(|error| storage_error(&error))?
            .ok_or_else(|| message_not_found(message_id))?;

        let merged = merge_classification(
            &state,
            bucket,
            sub_kind,
            extracted_code,
            source,
            hard_priority,
        );
        self.conn
            .execute(
                "UPDATE messages
                 SET category_bucket = ?1,
                     sub_kind = ?2,
                     category_source = ?3,
                     category_override = ?4,
                     extracted_code = ?5
                 WHERE id = ?6",
                (
                    &merged.category_bucket,
                    &merged.sub_kind,
                    &merged.category_source,
                    &merged.category_override,
                    &merged.extracted_code,
                    message_id.to_string(),
                ),
            )
            .map_err(|error| storage_error(&error))?;

        self.conn
            .execute(
                "UPDATE message_ai_summaries
                 SET category_bucket = ?1,
                     sub_kind = ?2,
                     extracted_code = COALESCE(?3, extracted_code)
                 WHERE message_id = ?4",
                (
                    &merged.category_bucket,
                    &merged.sub_kind,
                    &merged.extracted_code,
                    message_id.to_string(),
                ),
            )
            .map_err(|error| storage_error(&error))?;

        Ok(merged.bucket_updated)
    }

    /// 便捷落库 L0 分类结果。
    ///
    /// # Errors
    ///
    /// 当落库失败时返回错误。
    pub fn apply_l0_classification(
        &self,
        message_id: mailbox_core::MessageId,
        result: &ClassificationResult,
    ) -> AppResult<bool> {
        self.merge_message_classification(
            message_id,
            result.category_bucket,
            result.sub_kind,
            result.extracted_code.as_deref(),
            result.source,
            result.hard_priority,
        )
    }

    /// 用户手动设置或清除分类覆盖锁定（`None` 表示解除手动锁定并交回 `l0`）。
    ///
    /// # Errors
    ///
    /// 当邮件不存在或写入失败时返回错误。
    pub fn set_message_category_override(
        &self,
        message_id: mailbox_core::MessageId,
        category_bucket: Option<CategoryBucket>,
    ) -> AppResult<()> {
        if let Some(bucket) = category_bucket {
            self.merge_message_classification(
                message_id,
                bucket,
                None,
                None,
                CategorySource::User,
                true,
            )?;
            Ok(())
        } else {
            let changed = self
                .conn
                .execute(
                    "UPDATE messages
                     SET category_override = NULL,
                         category_source = CASE WHEN category_source = 'user' THEN NULL ELSE category_source END
                     WHERE id = ?1",
                    [message_id.to_string()],
                )
                .map_err(|error| storage_error(&error))?;
            if changed == 0 {
                return Err(message_not_found(message_id));
            }
            Ok(())
        }
    }

    /// 在通知派发前抑制已被规则移出收件箱、标为已读或显式标记跳过通知的 `notification_intents`。
    ///
    /// # Errors
    ///
    /// 当数据库更新失败时返回 `AppError::Storage`。
    pub fn suppress_rule_handled_notification_intents(
        &self,
        account_id: mailbox_core::AccountId,
    ) -> AppResult<u32> {
        let changed = self
            .conn
            .execute(
                "
                UPDATE notification_intents
                SET status = 'suppressed',
                    suppressed_reason = 'SUPPRESSED_BY_RULE'
                WHERE account_id = ?1
                  AND status = 'pending'
                  AND EXISTS (
                      SELECT 1 FROM messages m
                      JOIN folders f ON f.id = m.folder_id
                      WHERE m.id = notification_intents.message_id
                        AND (
                            COALESCE(f.special_use, '') <> 'inbox'
                            OR m.seen = 1
                            OR EXISTS (
                                SELECT 1 FROM rule_applied_actions r
                                WHERE r.message_id = m.id
                                  AND r.action_kind IN ('skip_notification', 'mark_read', 'move_to_folder', 'mark_junk', 'delete')
                            )
                        )
                  )
                ",
                [account_id.to_string()],
            )
            .map_err(|error| storage_error(&error))?;
        Ok(u32::try_from(changed).unwrap_or(u32::MAX))
    }

    /// 延后提醒（Snooze）：`Some(until_epoch)` 写入延后截止时间并保存原文件夹；`None` 立即恢复。
    ///
    /// # Errors
    ///
    /// 当时间戳不合法、邮件不存在或数据库写入失败时返回错误。
    pub fn snooze_message(
        &self,
        message_id: mailbox_core::MessageId,
        snoozed_until_epoch: Option<i64>,
        now_epoch_secs: i64,
    ) -> AppResult<Option<i64>> {
        if let Some(until) = snoozed_until_epoch {
            if until <= now_epoch_secs {
                return Err(AppError::validation(
                    "SNOOZE_TIME_IN_PAST",
                    "snooze target time must be in the future",
                ));
            }
            let changed = self
                .conn
                .execute(
                    "UPDATE messages
                     SET snoozed_until_epoch = ?1,
                         snooze_return_folder_id = COALESCE(snooze_return_folder_id, folder_id)
                     WHERE id = ?2",
                    (until, message_id.to_string()),
                )
                .map_err(|error| storage_error(&error))?;
            if changed == 0 {
                return Err(message_not_found(message_id));
            }
            return Ok(Some(until));
        }

        let changed = self
            .conn
            .execute(
                "UPDATE messages
                 SET folder_id = CASE
                         WHEN snooze_return_folder_id IS NOT NULL
                              AND EXISTS (SELECT 1 FROM folders f WHERE f.id = messages.snooze_return_folder_id)
                         THEN snooze_return_folder_id
                         ELSE folder_id
                     END,
                     snoozed_until_epoch = NULL,
                     snooze_return_folder_id = NULL
                 WHERE id = ?1",
                [message_id.to_string()],
            )
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(message_not_found(message_id));
        }
        Ok(None)
    }

    /// 自动取消已到期的 Snooze 邮件（`snoozed_until_epoch <= now`），恢复原文件夹并返回受影响邮件 ID。
    ///
    /// # Errors
    ///
    /// 当数据库读写失败时返回 `AppError::Storage`。
    pub fn unsnooze_due_messages(
        &self,
        now_epoch_secs: i64,
    ) -> AppResult<Vec<mailbox_core::MessageId>> {
        self.unsnooze_due_messages_batch(now_epoch_secs, u32::MAX)
    }

    /// 查询下一次到期时间，空队列时返回 None。
    pub fn next_snooze_due(&self) -> AppResult<Option<i64>> {
        self.conn
            .query_row(
                "SELECT MIN(snoozed_until_epoch) FROM messages WHERE snoozed_until_epoch IS NOT NULL",
                [],
                |row| row.get(0),
            )
            .map_err(|error| storage_error(&error))
    }

    /// 每轮最多恢复 limit 封，避免在积压时长时间占用写连接。
    pub fn unsnooze_due_messages_batch(
        &self,
        now_epoch_secs: i64,
        limit: u32,
    ) -> AppResult<Vec<mailbox_core::MessageId>> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "UPDATE messages
                 SET folder_id = COALESCE(
                         (SELECT f.id FROM folders f
                          WHERE f.id = messages.snooze_return_folder_id
                            AND f.account_id = messages.account_id),
                         folder_id
                     ),
                     snoozed_until_epoch = NULL,
                     snooze_return_folder_id = NULL
                 WHERE rowid IN (
                     SELECT rowid FROM messages
                     WHERE snoozed_until_epoch IS NOT NULL AND snoozed_until_epoch <= ?1
                     ORDER BY snoozed_until_epoch, rowid
                     LIMIT ?2
                 )
                 RETURNING id",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = stmt
            .query_map((now_epoch_secs, limit), |row| parse_uuid_column(row, 0))
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }
}
