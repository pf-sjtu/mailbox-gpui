use crate::*;

mod dispatch_batch;

impl MailboxStore {
    /// 在同步落库成功的同一写事务边界内持久化通知候选。
    ///
    /// `(commit_id, message_id)` 是幂等键：重试同一提交不会重复弹窗。返回本次新插入数，
    /// native dispatcher 可随后通过 `list_pending_notification_intents` 拉取并投递。
    pub fn persist_notification_intents_for_commit(
        &self,
        commit_id: &str,
        candidates: &[NewMailNotification],
    ) -> AppResult<u32> {
        if commit_id.trim().is_empty() {
            return Err(AppError::validation(
                "NOTIFICATION_INTENT_COMMIT_ID_REQUIRED",
                "notification intent requires a non-empty commit id",
            ));
        }
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        let mut inserted = 0_u32;
        for candidate in candidates {
            let changed = tx.execute(
                "INSERT OR IGNORE INTO notification_intents (
                    commit_id, account_id, message_id, folder_id, sender, subject, action_json, status
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending')",
                (
                    commit_id,
                    candidate.account_id.to_string(),
                    candidate.message_id.to_string(),
                    candidate.folder_id.to_string(),
                    candidate.sender.as_str(),
                    candidate.subject.as_str(),
                    candidate.action_json.as_str(),
                ),
            ).map_err(|error| storage_error(&error))?;
            inserted = inserted.saturating_add(u32::try_from(changed).unwrap_or(u32::MAX));
        }
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(inserted)
    }

    /// 读取尚未交给系统通知层的 intents；读取不改变状态，避免 dispatcher 崩溃丢失通知。
    #[allow(clippy::too_many_lines)]
    pub fn list_pending_notification_intents(
        &self,
        limit: u32,
    ) -> AppResult<Vec<NotificationIntent>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut statement = self
            .conn
            .prepare(
                "SELECT commit_id, account_id, folder_id, message_id, sender, subject, action_json,
                    status, retry_count, next_attempt_at_epoch_secs, suppressed_reason
             FROM notification_intents WHERE status = 'pending'
               AND next_attempt_at_epoch_secs <= CAST(strftime('%s', 'now') AS INTEGER)
             ORDER BY created_at, rowid LIMIT ?1",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([i64::from(limit)], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, i64>(8)?,
                    row.get::<_, i64>(9)?,
                    row.get::<_, Option<String>>(10)?,
                ))
            })
            .map_err(|error| storage_error(&error))?;
        let raw = rows
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))?;
        raw.into_iter()
            .map(
                |(
                    commit_id,
                    account_id,
                    folder_id,
                    message_id,
                    sender,
                    subject,
                    action_json,
                    status,
                    retry_count,
                    next_attempt_at_epoch_secs,
                    suppressed_reason,
                )| {
                    let status = match status.as_str() {
                        "pending" => NotificationIntentStatus::Pending,
                        "suppressed" => NotificationIntentStatus::Suppressed,
                        "delivered" => NotificationIntentStatus::Delivered,
                        _ => {
                            return Err(AppError::Storage {
                                code: "NOTIFICATION_INTENT_STATUS".to_owned(),
                                message: format!("unknown notification intent status: {status}"),
                                retryable: false,
                            });
                        }
                    };
                    Ok(NotificationIntent {
                        commit_id,
                        notification: NewMailNotification {
                            account_id: uuid::Uuid::parse_str(&account_id).map_err(|error| {
                                AppError::Storage {
                                    code: "NOTIFICATION_INTENT_ACCOUNT_ID".to_owned(),
                                    message: error.to_string(),
                                    retryable: false,
                                }
                            })?,
                            folder_id: uuid::Uuid::parse_str(&folder_id).map_err(|error| {
                                AppError::Storage {
                                    code: "NOTIFICATION_INTENT_FOLDER_ID".to_owned(),
                                    message: error.to_string(),
                                    retryable: false,
                                }
                            })?,
                            message_id: uuid::Uuid::parse_str(&message_id).map_err(|error| {
                                AppError::Storage {
                                    code: "NOTIFICATION_INTENT_MESSAGE_ID".to_owned(),
                                    message: error.to_string(),
                                    retryable: false,
                                }
                            })?,
                            sender,
                            subject,
                            action_json,
                        },
                        status,
                        retry_count: u32::try_from(retry_count).map_err(|error| {
                            AppError::Storage {
                                code: "NOTIFICATION_INTENT_RETRY_COUNT".to_owned(),
                                message: error.to_string(),
                                retryable: false,
                            }
                        })?,
                        next_attempt_at_epoch_secs: Some(next_attempt_at_epoch_secs),
                        suppressed_reason,
                    })
                },
            )
            .collect()
    }

    /// 系统层确认 Toast 已交给 OS 后完成 intent，并同步既有邮件级投递去重记录。
    pub fn mark_notification_intent_delivered(
        &self,
        commit_id: &str,
        message_id: mailbox_core::MessageId,
        delivered_at_epoch_secs: i64,
    ) -> AppResult<()> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        let account_id: String = tx
            .query_row(
                "SELECT account_id FROM notification_intents
             WHERE commit_id = ?1 AND message_id = ?2 AND status = 'pending'",
                (commit_id, message_id.to_string()),
                |row| row.get(0),
            )
            .map_err(|error| storage_error(&error))?;
        let changed = tx
            .execute(
                "UPDATE notification_intents SET status = 'delivered', delivered_at_epoch_secs = ?1
             WHERE commit_id = ?2 AND message_id = ?3 AND status = 'pending'",
                (delivered_at_epoch_secs, commit_id, message_id.to_string()),
            )
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(AppError::validation(
                "NOTIFICATION_INTENT_NOT_PENDING",
                "notification intent is absent or already delivered",
            ));
        }
        tx.execute(
            "INSERT OR IGNORE INTO mail_notification_deliveries (account_id, message_id, delivered_at_epoch_secs)
             VALUES (?1, ?2, ?3)",
            (account_id, message_id.to_string(), delivered_at_epoch_secs),
        ).map_err(|error| storage_error(&error))?;
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 将被策略拒绝的 intent 终结为 suppressed；DND 结束后不会补发历史邮件。
    pub fn mark_notification_intent_suppressed(
        &self,
        commit_id: &str,
        message_id: mailbox_core::MessageId,
        reason: &str,
    ) -> AppResult<()> {
        let changed = self
            .conn
            .execute(
                "UPDATE notification_intents SET status = 'suppressed', suppressed_reason = ?1
             WHERE commit_id = ?2 AND message_id = ?3 AND status = 'pending'",
                (reason, commit_id, message_id.to_string()),
            )
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(AppError::validation(
                "NOTIFICATION_INTENT_NOT_PENDING",
                "notification intent is absent or no longer pending",
            ));
        }
        Ok(())
    }

    /// 一次短写事务终结一批被明确抑制的通知。已经终结的 intent 保持原状态。
    ///
    /// # Errors
    ///
    /// 写入或提交失败时返回错误。
    pub fn mark_notification_intents_suppressed(
        &self,
        suppressed: &[(String, mailbox_core::MessageId, &str)],
    ) -> AppResult<usize> {
        if suppressed.is_empty() {
            return Ok(0);
        }
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        let changed =
            {
                let mut statement = tx.prepare_cached(
                "UPDATE notification_intents SET status = 'suppressed', suppressed_reason = ?1
                 WHERE commit_id = ?2 AND message_id = ?3 AND status = 'pending'",
            ).map_err(|error| storage_error(&error))?;
                let mut changed = 0;
                for (commit_id, message_id, reason) in suppressed {
                    changed += statement
                        .execute((reason, commit_id, message_id.to_string()))
                        .map_err(|error| storage_error(&error))?;
                }
                changed
            };
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(changed)
    }

    /// native dispatcher 的暂时错误使用与 outbox 一致的有界指数退避；第六次转 suppressed。
    pub fn mark_notification_intent_retry(
        &self,
        commit_id: &str,
        message_id: mailbox_core::MessageId,
        now_epoch_secs: i64,
        jitter_seconds: i64,
    ) -> AppResult<()> {
        let retry_count: i64 = self.conn.query_row(
            "SELECT retry_count FROM notification_intents WHERE commit_id = ?1 AND message_id = ?2 AND status = 'pending'",
            (commit_id, message_id.to_string()), |row| row.get(0),
        ).map_err(|error| storage_error(&error))?;
        let terminal = retry_count >= i64::from(OUTBOX_MAX_AUTOMATIC_RETRIES - 1);
        let changed = self.conn.execute(
            "UPDATE notification_intents
             SET status = CASE WHEN ?1 THEN 'suppressed' ELSE 'pending' END,
                 retry_count = retry_count + 1,
                 next_attempt_at_epoch_secs = CASE WHEN ?1 THEN 0 ELSE ?2 END,
                 suppressed_reason = CASE WHEN ?1 THEN 'NOTIFICATION_DELIVERY_RETRY_EXHAUSTED' ELSE NULL END
             WHERE commit_id = ?3 AND message_id = ?4 AND status = 'pending'",
            (terminal, now_epoch_secs.saturating_add(outbox_retry_delay_seconds(u32::try_from(retry_count.saturating_add(1)).unwrap_or(u32::MAX), jitter_seconds)), commit_id, message_id.to_string()),
        ).map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(AppError::validation(
                "NOTIFICATION_INTENT_NOT_PENDING",
                "notification intent is absent or no longer pending",
            ));
        }
        Ok(())
    }

    /// 同步本轮结束后的 Windows Toast 摘要：最新 Inbox 邮件 + 全账户 Inbox 未读合计。
    ///
    /// `new_count == 0` 或 Inbox 无邮件时返回 `None`（调用方回退为仅计数文案）。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn new_mail_toast_summary(&self, new_count: u32) -> AppResult<Option<NewMailToastSummary>> {
        if new_count == 0 {
            return Ok(None);
        }
        let unread_count = self.count_inbox_unread_total()?;
        let Some(latest) = self.list_unified_inbox_envelopes(1, 0)?.into_iter().next() else {
            return Ok(None);
        };
        Ok(Some(NewMailToastSummary {
            new_count,
            unread_count,
            sender: notification_sender(&latest.from),
            subject: notification_subject(&latest.subject, 60),
            snippet: notification_snippet(&latest.snippet, 100),
            date_epoch: latest.date_epoch,
            account_id: latest.account_id,
            folder_id: latest.folder_id,
            message_id: latest.id,
            action_json: notification_action_json(latest.account_id, latest.folder_id, latest.id),
        }))
    }

    /// 判断邮件通知是否已经成功投递。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn mail_notification_already_delivered(
        &self,
        message_id: mailbox_core::MessageId,
    ) -> AppResult<bool> {
        let count: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM mail_notification_deliveries WHERE message_id = ?1",
                [message_id.to_string()],
                |row| row.get(0),
            )
            .map_err(|error| storage_error(&error))?;
        Ok(count > 0)
    }

    /// 记录邮件通知已成功投递，用于后续去重。
    ///
    /// # Errors
    ///
    /// 当邮件不存在或写入失败时返回错误。
    pub fn record_mail_notification_delivered(
        &self,
        message_id: mailbox_core::MessageId,
        delivered_at_epoch_secs: i64,
    ) -> AppResult<()> {
        let message = self.message_envelope(message_id)?;
        self.conn
            .execute(
                "
                INSERT OR IGNORE INTO mail_notification_deliveries (
                    account_id, message_id, delivered_at_epoch_secs
                )
                VALUES (?1, ?2, ?3)
                ",
                (
                    message.account_id.to_string(),
                    message.id.to_string(),
                    delivered_at_epoch_secs,
                ),
            )
            .map_err(|error| storage_error(&error))?;
        Ok(())
    }
}
