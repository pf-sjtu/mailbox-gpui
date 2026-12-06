use crate::store::outbox::insert_outbox_operation_in_tx;
use crate::*;
use std::collections::HashSet;

impl MailboxStore {
    /// 更新本地邮件标准标志缓存。
    ///
    /// # Errors
    ///
    /// 当邮件不存在或写入失败时返回错误。
    pub fn update_message_flags(
        &self,
        message_id: mailbox_core::MessageId,
        seen: Option<bool>,
        flagged: Option<bool>,
    ) -> AppResult<()> {
        let changed = self
            .conn
            .execute(
                "
                UPDATE messages
                SET seen = COALESCE(?1, seen),
                    flagged = COALESCE(?2, flagged)
                WHERE id = ?3
                ",
                (
                    seen.map(i64::from),
                    flagged.map(i64::from),
                    message_id.to_string(),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(AppError::NotFound {
                code: "MESSAGE_NOT_FOUND".to_owned(),
                message: format!("message {message_id} not found"),
            });
        }
        Ok(())
    }

    /// 批量返回邮件 ID → 账户 ID 映射（批量操作按账户分组用，一次 IN 查询）。
    ///
    /// # Errors
    ///
    /// 当查询失败或字段非法时返回错误。
    pub fn message_account_ids(
        &self,
        message_ids: &[mailbox_core::MessageId],
    ) -> AppResult<HashMap<mailbox_core::MessageId, mailbox_core::AccountId>> {
        if message_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let placeholders = message_ids
            .iter()
            .enumerate()
            .map(|(index, _)| format!("?{}", index + 1))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!("SELECT id, account_id FROM messages WHERE id IN ({placeholders})");
        let mut statement = self
            .conn
            .prepare(&sql)
            .map_err(|error| storage_error(&error))?;
        let params: Vec<String> = message_ids.iter().map(ToString::to_string).collect();
        let rows = statement
            .query_map(params_from_iter(params.iter()), |row| {
                Ok((parse_uuid_column(row, 0)?, parse_uuid_column(row, 1)?))
            })
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<HashMap<_, _>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 单事务批量设置 seen 并同时入队对应的服务端 `SetFlags` 操作。
    ///
    /// 本地状态与同步意图要么一起提交、要么一起回滚，避免「已读已改但远端不回放」的崩溃窗口。
    /// 返回实际更新到的邮件 ID（不存在的跳过）。
    ///
    /// # Errors
    ///
    /// 当写入失败时整体回滚并返回错误。
    pub fn set_messages_seen_with_outbox(
        &self,
        updates: &[(mailbox_core::MessageId, Option<OutboxOperation>)],
        seen: bool,
    ) -> AppResult<Vec<mailbox_core::MessageId>> {
        if updates.is_empty() {
            return Ok(Vec::new());
        }
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        let mut updated_ids = Vec::with_capacity(updates.len());
        {
            let mut enqueue = tx
                .prepare(
                    "
                    INSERT INTO outbox_operations (
                        id, account_id, op_kind, payload_json, status, retry_count, last_error_json
                    )
                    VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                    ",
                )
                .map_err(|error| storage_error(&error))?;
            // 集合更新：每块一条 `UPDATE ... WHERE id IN (...)`，避免逐行 UPDATE。
            // SQLite 变量上限约 999，块内留余量取 500。
            for chunk in updates.chunks(500) {
                let placeholders = (1..=chunk.len())
                    .map(|index| format!("?{index}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let id_params: Vec<String> = chunk.iter().map(|(id, _)| id.to_string()).collect();
                // 先查块内存在的 id（将实际被 UPDATE 命中的行）。
                let existing_sql = format!("SELECT id FROM messages WHERE id IN ({placeholders})");
                let mut probe = tx
                    .prepare(&existing_sql)
                    .map_err(|error| storage_error(&error))?;
                let existing: HashSet<mailbox_core::MessageId> = probe
                    .query_map(params_from_iter(id_params.iter()), |row| {
                        parse_uuid_column(row, 0)
                    })
                    .map_err(|error| storage_error(&error))?
                    .collect::<Result<_, _>>()
                    .map_err(|error| storage_error(&error))?;
                drop(probe);
                if existing.is_empty() {
                    continue;
                }
                let update_sql = format!(
                    "UPDATE messages SET seen = ?{} WHERE id IN ({placeholders})",
                    chunk.len() + 1
                );
                let mut update_params = id_params;
                update_params.push(i64::from(seen).to_string());
                tx.execute(&update_sql, params_from_iter(update_params.iter()))
                    .map_err(|error| storage_error(&error))?;
                for (message_id, operation) in chunk {
                    if !existing.contains(message_id) {
                        continue;
                    }
                    updated_ids.push(*message_id);
                    if let Some(operation) = operation {
                        enqueue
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
                    }
                }
            }
        }
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(updated_ids)
    }

    /// 单事务：本地移动 + outbox 意图同事务提交，任一失败整体回滚。
    ///
    /// # Errors
    ///
    /// 当邮件/目标文件夹不存在、跨账户或写入失败时返回错误。
    pub fn move_message_to_folder_with_outbox(
        &self,
        message_id: mailbox_core::MessageId,
        target_folder_id: mailbox_core::FolderId,
        operations: &[OutboxOperation],
    ) -> AppResult<()> {
        self.update_message_state_with_outbox(
            message_id,
            Some(target_folder_id),
            None,
            None,
            None,
            None,
            operations,
        )
    }

    /// 单事务：复制邮件（信封/附件/标签/全文索引）+ 可选 outbox 意图。
    ///
    /// 搜索索引处理：源已有 FTS 行时同事务继承完整分词内容；源无索引时
    /// 用信封与附件名建立兜底文档（与 `reindex_missing_search_from_envelopes`
    /// 口径一致，不虚构未下载正文）。索引写入失败则整个复制回滚。
    ///
    /// # Errors
    ///
    /// 当邮件/目标文件夹不存在、跨账户或写入失败时返回错误。
    #[allow(
        clippy::too_many_lines,
        reason = "复制行、附件、标签、索引继承与 outbox 意图必须保持单事务顺序可审查"
    )]
    pub fn copy_message_to_folder_with_outbox(
        &self,
        source_message_id: mailbox_core::MessageId,
        new_message_id: mailbox_core::MessageId,
        target_folder_id: mailbox_core::FolderId,
        operations: &[OutboxOperation],
    ) -> AppResult<()> {
        let source = self.message_envelope(source_message_id)?;
        let target = self.folder_by_id(target_folder_id)?;
        if source.account_id != target.account_id {
            return Err(AppError::validation(
                "MESSAGE_COPY_CROSS_ACCOUNT",
                "message copy target folder must belong to the same account",
            ));
        }
        // 兜底索引文档的附件名在事务外收集（只读，不影响原子性）。
        let attachment_names: Vec<String> = {
            let mut statement = self
                .conn
                .prepare("SELECT filename FROM attachments WHERE message_id = ?1")
                .map_err(|error| storage_error(&error))?;
            let rows = statement
                .query_map([source_message_id.to_string()], |row| {
                    row.get::<_, String>(0)
                })
                .map_err(|error| storage_error(&error))?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|error| storage_error(&error))?
        };
        let fallback_sender = match source
            .from
            .display_name
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            Some(name) => format!("{name} {}", source.from.address),
            None => source.from.address.clone(),
        };
        let fallback_attachment_names = join_search_values(attachment_names);
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        let changed = tx
            .execute(
                "
                INSERT INTO messages (
                    id, account_id, folder_id, from_display_name, from_address,
                    subject, snippet, seen, flagged, pinned, thread_id, has_attachment,
                    body_ref, date_epoch, thread_subject, rfc_message_id, in_reply_to, references_ids
                )
                SELECT ?1, account_id, ?2, from_display_name, from_address,
                    subject, snippet, seen, flagged, pinned, thread_id, has_attachment,
                    body_ref, date_epoch, thread_subject, rfc_message_id, in_reply_to, references_ids
                FROM messages
                WHERE id = ?3
                ",
                (
                    new_message_id.to_string(),
                    target_folder_id.to_string(),
                    source_message_id.to_string(),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(message_not_found(source_message_id));
        }
        super::thread_references::refresh_thread_references(&tx, &new_message_id.to_string())?;

        tx.execute(
            "
            INSERT INTO attachments (
                message_id, filename, mime_type, size, blob_ref, is_inline, content_id
            )
            SELECT ?1, filename, mime_type, size, blob_ref, is_inline, content_id
            FROM attachments
            WHERE message_id = ?2
            ",
            (new_message_id.to_string(), source_message_id.to_string()),
        )
        .map_err(|error| storage_error(&error))?;

        tx.execute(
            "
            INSERT INTO message_labels (message_id, label)
            SELECT ?1, label
            FROM message_labels
            WHERE message_id = ?2
            ",
            (new_message_id.to_string(), source_message_id.to_string()),
        )
        .map_err(|error| storage_error(&error))?;

        // 复制完整索引（含正文深处的词项），并保留历史覆盖缺口。
        let id = new_message_id.to_string();
        let source_id = source_message_id.to_string();
        if let Some(row) = super::search_fts::read(&tx, &source_id)? {
            if row.legacy {
                super::search_fts::copy_legacy(&tx, &row, &id)?;
            } else {
                super::search_fts::insert(&tx, &id, row.columns.each_ref().map(String::as_str))?;
            }
            super::search_position_repair::repair_copied_positions(&tx, &source_id, &id)?;
        } else {
            super::search_index::write_fts_row(
                &tx,
                &id,
                &tokenize_search_text(&source.subject),
                &tokenize_search_text(&source.snippet),
                &tokenize_search_text(&fallback_sender),
                "",
                &tokenize_search_list(&fallback_attachment_names),
            )?;
        }
        for operation in operations {
            insert_outbox_operation_in_tx(&tx, operation)?;
        }
        tx.commit().map_err(|error| storage_error(&error))
    }

    /// 单事务：邮件本地状态（目标文件夹/flags/pinned/labels）+ outbox 意图，任一失败整体回滚。
    ///
    /// `target_folder_id` 为 `Some` 时执行移动并做同账户校验；`labels` 为 `Some`
    /// 时整体替换标签集合。供 `mark_junk` 等「移动 + 标签 + 多条意图」场景复用。
    ///
    /// # Errors
    ///
    /// 当邮件不存在、跨账户移动或写入失败时返回错误。
    #[allow(clippy::too_many_arguments)]
    pub fn update_message_state_with_outbox(
        &self,
        message_id: mailbox_core::MessageId,
        target_folder_id: Option<mailbox_core::FolderId>,
        seen: Option<bool>,
        flagged: Option<bool>,
        pinned: Option<bool>,
        labels: Option<&[String]>,
        operations: &[OutboxOperation],
    ) -> AppResult<()> {
        let message = self.message_envelope(message_id)?;
        if let Some(target_folder_id) = target_folder_id {
            let target = self.folder_by_id(target_folder_id)?;
            if message.account_id != target.account_id {
                return Err(AppError::validation(
                    "MESSAGE_MOVE_CROSS_ACCOUNT",
                    "message move target folder must belong to the same account",
                ));
            }
        }
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        if let Some(target_folder_id) = target_folder_id {
            tx.execute(
                "UPDATE messages SET folder_id = ?1 WHERE id = ?2",
                (target_folder_id.to_string(), message_id.to_string()),
            )
            .map_err(|error| storage_error(&error))?;
        }
        if seen.is_some() || flagged.is_some() {
            tx.execute(
                "
                UPDATE messages
                SET seen = COALESCE(?1, seen),
                    flagged = COALESCE(?2, flagged)
                WHERE id = ?3
                ",
                (
                    seen.map(i64::from),
                    flagged.map(i64::from),
                    message_id.to_string(),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        }
        if let Some(pinned) = pinned {
            tx.execute(
                "UPDATE messages SET pinned = ?1 WHERE id = ?2",
                (i64::from(pinned), message_id.to_string()),
            )
            .map_err(|error| storage_error(&error))?;
        }
        if let Some(labels) = labels {
            tx.execute(
                "DELETE FROM message_labels WHERE message_id = ?1",
                [message_id.to_string()],
            )
            .map_err(|error| storage_error(&error))?;
            let mut statement = tx
                .prepare(
                    "
                    INSERT OR IGNORE INTO message_labels (message_id, label)
                    VALUES (?1, ?2)
                    ",
                )
                .map_err(|error| storage_error(&error))?;
            for label in labels.iter().filter(|label| !label.trim().is_empty()) {
                statement
                    .execute((message_id.to_string(), label.trim()))
                    .map_err(|error| storage_error(&error))?;
            }
        }
        for operation in operations {
            insert_outbox_operation_in_tx(&tx, operation)?;
        }
        tx.commit().map_err(|error| storage_error(&error))
    }

    /// 更新本地置顶状态。
    ///
    /// # Errors
    ///
    /// 当邮件不存在或写入失败时返回错误。
    pub fn update_message_pinned(
        &self,
        message_id: mailbox_core::MessageId,
        pinned: bool,
    ) -> AppResult<()> {
        let changed = self
            .conn
            .execute(
                "UPDATE messages SET pinned = ?1 WHERE id = ?2",
                (i64::from(pinned), message_id.to_string()),
            )
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(message_not_found(message_id));
        }
        Ok(())
    }

    /// 替换邮件自定义标签集合。
    ///
    /// # Errors
    ///
    /// 当邮件不存在或写入失败时返回错误。
    pub fn replace_message_labels(
        &self,
        message_id: mailbox_core::MessageId,
        labels: &[String],
    ) -> AppResult<()> {
        self.ensure_message_exists(message_id)?;
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        tx.execute(
            "DELETE FROM message_labels WHERE message_id = ?1",
            [message_id.to_string()],
        )
        .map_err(|error| storage_error(&error))?;
        {
            let mut statement = tx
                .prepare(
                    "
                    INSERT OR IGNORE INTO message_labels (message_id, label)
                    VALUES (?1, ?2)
                    ",
                )
                .map_err(|error| storage_error(&error))?;
            for label in labels.iter().filter(|label| !label.trim().is_empty()) {
                statement
                    .execute((message_id.to_string(), label.trim()))
                    .map_err(|error| storage_error(&error))?;
            }
        }
        tx.commit().map_err(|error| storage_error(&error))
    }

    /// 读取邮件自定义标签集合。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn message_labels(&self, message_id: mailbox_core::MessageId) -> AppResult<Vec<String>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT label
                FROM message_labels
                WHERE message_id = ?1
                ORDER BY label
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([message_id.to_string()], |row| row.get::<_, String>(0))
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 读取单封邮件信封。
    ///
    /// # Errors
    ///
    /// 当邮件不存在或读取失败时返回错误。
    pub fn message_envelope(
        &self,
        message_id: mailbox_core::MessageId,
    ) -> AppResult<MessageEnvelope> {
        self.conn
            .query_row(
                "
                SELECT id, account_id, folder_id, from_display_name, from_address,
                    subject, snippet, seen, flagged, pinned, has_attachment, date_epoch
                FROM messages
                WHERE id = ?1
                ",
                [message_id.to_string()],
                message_envelope_from_row,
            )
            .map_err(|error| match error {
                rusqlite::Error::QueryReturnedNoRows => message_not_found(message_id),
                other => storage_error(&other),
            })
    }

    /// 读取用于回复的原始标识与 References 头。
    ///
    /// # Errors
    ///
    /// 邮件不存在或无法查询时返回存储错误。
    pub fn message_reply_reference(
        &self,
        message_id: mailbox_core::MessageId,
    ) -> AppResult<(Option<String>, Option<String>)> {
        self.conn
            .query_row(
                "SELECT rfc_message_id, references_ids FROM messages WHERE id = ?1",
                [message_id.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(|error| storage_error(&error))
    }

    pub(crate) fn ensure_message_exists(
        &self,
        message_id: mailbox_core::MessageId,
    ) -> AppResult<()> {
        self.conn
            .query_row(
                "SELECT 1 FROM messages WHERE id = ?1",
                [message_id.to_string()],
                |_| Ok(()),
            )
            .map_err(|error| match error {
                rusqlite::Error::QueryReturnedNoRows => message_not_found(message_id),
                other => storage_error(&other),
            })
    }

    /// 更新邮件正文 blob 引用。
    ///
    /// # Errors
    ///
    /// 当邮件不存在或更新失败时返回 `AppError::Storage`。
    pub fn set_message_body_ref(
        &self,
        message_id: mailbox_core::MessageId,
        body_ref: &str,
    ) -> AppResult<()> {
        self.conn
            .execute(
                "UPDATE messages SET body_ref = ?1 WHERE id = ?2",
                (body_ref, message_id.to_string()),
            )
            .map_err(|error| storage_error(&error))
            .and_then(|updated| {
                if updated == 0 {
                    Err(AppError::NotFound {
                        code: "MESSAGE_NOT_FOUND".to_owned(),
                        message: format!("message {message_id} not found"),
                    })
                } else {
                    Ok(())
                }
            })
    }

    /// 更新邮件 `date_epoch`（用于修复错误解析的服务端日期）。
    ///
    /// # Errors
    ///
    /// 当邮件不存在或更新失败时返回 `AppError::Storage`。
    pub fn update_message_date_epoch(
        &self,
        message_id: mailbox_core::MessageId,
        date_epoch: i64,
    ) -> AppResult<()> {
        self.conn
            .execute(
                "UPDATE messages SET date_epoch = ?1 WHERE id = ?2",
                (date_epoch, message_id.to_string()),
            )
            .map_err(|error| storage_error(&error))
            .and_then(|updated| {
                if updated == 0 {
                    Err(AppError::NotFound {
                        code: "MESSAGE_NOT_FOUND".to_owned(),
                        message: format!("message {message_id} not found"),
                    })
                } else {
                    Ok(())
                }
            })
    }

    /// 读取邮件正文 blob 引用。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回 `AppError::Storage`。
    pub fn message_body_ref(
        &self,
        message_id: mailbox_core::MessageId,
    ) -> AppResult<Option<String>> {
        self.conn
            .query_row(
                "SELECT body_ref FROM messages WHERE id = ?1",
                [message_id.to_string()],
                |row| row.get::<_, Option<String>>(0),
            )
            .map_err(|error| storage_error(&error))
    }
}
