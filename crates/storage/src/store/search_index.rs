use super::search_fts;
use crate::*;

const FULL_INDEX_BODY_MAX_BYTES: usize = 64 * 1024;

fn preview_from_body(body_text: &str) -> String {
    let body_text = mailbox_core::preview::strip_image_placeholders(body_text);
    let words = body_text
        .lines()
        .map(str::trim)
        .take_while(|line| *line != "--" && !line.starts_with("-----Original Message-----"))
        .filter(|line| !line.starts_with('>'))
        .flat_map(str::split_whitespace);
    let preview = words
        .enumerate()
        .flat_map(|(number, word)| (number > 0).then_some(' ').into_iter().chain(word.chars()))
        .take(160)
        .collect::<String>();
    preview.trim_end().to_owned()
}

fn backfill_body_preview(
    tx: &rusqlite::Transaction<'_>,
    message_id: &str,
    snippet_raw: &str,
    subject_raw: &str,
    body_text: &str,
) -> AppResult<()> {
    if !body_text.is_empty()
        && (snippet_raw.trim().is_empty()
            || snippet_raw.trim() == subject_raw.trim()
            || mailbox_core::preview::damaged_preview(snippet_raw))
    {
        let preview = preview_from_body(body_text);
        if !preview.is_empty() && !preview.contains('\u{fffd}') {
            tx.execute(
                "UPDATE messages SET snippet=?1 WHERE id=?2",
                (&preview, message_id),
            )
            .map_err(|error| storage_error(&error))?;
        }
    }
    Ok(())
}

fn truncate_utf8_bytes(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// 返回索引可保留的正文前缀，按 UTF-8 字符边界截到 64 KiB。
#[must_use]
pub fn truncate_index_body(text: &str) -> &str {
    truncate_utf8_bytes(text, FULL_INDEX_BODY_MAX_BYTES)
}

pub(super) fn format_sender_field(from_display: Option<&str>, from_address: &str) -> String {
    match from_display.map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => format!("{name} {from_address}"),
        None => from_address.to_owned(),
    }
}

pub(super) fn write_fts_row(
    tx: &rusqlite::Transaction<'_>,
    message_id_str: &str,
    subject: &str,
    body: &str,
    sender: &str,
    recipients: &str,
    attachment_name: &str,
) -> AppResult<()> {
    search_fts::insert(
        tx,
        message_id_str,
        [subject, body, sender, recipients, attachment_name],
    )
}

impl MailboxStore {
    /// 增量写入或更新邮件全文索引。
    ///
    /// # Errors
    ///
    /// 当消息不存在或 FTS5 写入失败时返回 `AppError::Storage`。
    #[allow(clippy::too_many_arguments)]
    pub fn index_message_content(
        &self,
        message_id: mailbox_core::MessageId,
        sender: &str,
        recipients: &str,
        subject: &str,
        body: &str,
        attachment_name: &str,
    ) -> AppResult<()> {
        self.index_message_documents(&[SearchDocument {
            message_id,
            sender,
            recipients,
            subject,
            body,
            attachment_name,
        }])
    }

    /// 批量增量写入或更新邮件全文索引。
    ///
    /// # Errors
    ///
    /// 当 FTS5 写入失败时返回 `AppError::Storage`。
    pub fn index_message_documents(&self, documents: &[SearchDocument<'_>]) -> AppResult<()> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        for document in documents {
            Self::index_message_document_in_tx(&tx, document)?;
        }
        tx.commit().map_err(|error| storage_error(&error))
    }

    pub(super) fn index_message_document_in_tx(
        tx: &rusqlite::Transaction<'_>,
        document: &SearchDocument<'_>,
    ) -> AppResult<()> {
        let message_id_str = document.message_id.to_string();
        tx.prepare_cached("DELETE FROM search_message_rows WHERE message_id = ?1")
            .map_err(|error| storage_error(&error))?
            .execute([&message_id_str])
            .map_err(|error| storage_error(&error))?;
        super::search_position_repair::clear_gaps(tx, &message_id_str, true, true, true)?;
        write_fts_row(
            tx,
            &message_id_str,
            &tokenize_search_text(document.subject),
            &tokenize_search_text(document.body),
            &tokenize_search_text(document.sender),
            &tokenize_search_list(document.recipients),
            &tokenize_search_list(document.attachment_name),
        )
    }

    /// 批量写入新邮件全文索引。调用方需保证这些邮件尚未入索引。
    ///
    /// # Errors
    ///
    /// 当 FTS5 写入失败时返回 `AppError::Storage`。
    pub fn insert_new_message_documents(&self, documents: &[SearchDocument<'_>]) -> AppResult<()> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        {
            let mut token_cache = HashMap::new();
            for document in documents {
                let message_id_str = document.message_id.to_string();
                write_fts_row(
                    &tx,
                    &message_id_str,
                    &cached_tokenize_search_text(&mut token_cache, document.subject),
                    &cached_tokenize_search_text(&mut token_cache, document.body),
                    &cached_tokenize_search_text(&mut token_cache, document.sender),
                    &tokenize_search_list(document.recipients),
                    &tokenize_search_list(document.attachment_name),
                )?;
            }
        }
        tx.commit().map_err(|error| storage_error(&error))
    }

    /// 按正文前 64 KiB 纯文本、收件人(`to_cc`)与附件名更新全文索引，保留既有主题/发件人等索引列。
    ///
    /// # Errors
    ///
    /// 当邮件不存在或归属账户不匹配，或 FTS5 写入失败时返回错误。
    pub fn upsert_search_document_full(
        &self,
        account_id: mailbox_core::AccountId,
        message_id: mailbox_core::MessageId,
        to_cc: &str,
        body_text: &str,
        attachment_names: &str,
    ) -> AppResult<()> {
        self.write_full_search_document(
            account_id,
            message_id,
            to_cc,
            body_text,
            attachment_names,
            None,
        )
    }

    /// 从旧 Exchange 缓存修复摘要及全文索引，当前正文的引用和远端身份须一致。
    ///
    /// # Errors
    /// 存储或索引写入失败时返回错误。
    pub fn repair_ews_cached_search_document(
        &self,
        state: &super::body_cache::CompleteBodyState,
        message_id: mailbox_core::MessageId,
        to_cc: &str,
        body_text: &str,
        attachment_names: &str,
    ) -> AppResult<()> {
        let Some(cache) = state.reference.as_deref().zip(state.ews_item_id.as_deref()) else {
            return Ok(());
        };
        self.write_full_search_document(
            state.account_id,
            message_id,
            to_cc,
            body_text,
            attachment_names,
            Some(cache),
        )
    }

    fn write_full_search_document(
        &self,
        account_id: mailbox_core::AccountId,
        message_id: mailbox_core::MessageId,
        to_cc: &str,
        body_text: &str,
        attachment_names: &str,
        expected_ews_cache: Option<(&str, &str)>,
    ) -> AppResult<()> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        Self::write_full_search_document_in_tx(
            &tx,
            account_id,
            message_id,
            to_cc,
            body_text,
            attachment_names,
            expected_ews_cache,
        )?;
        tx.commit().map_err(|error| storage_error(&error))
    }

    /// 在同一事务发布修复后的 MIME 引用、列表预览和全文索引。
    ///
    /// # Errors
    /// 正文引用或全文索引写入失败时回滚并返回存储错误。
    pub fn publish_ews_charset_repair(
        &self,
        state: &super::body_cache::CompleteBodyState,
        message_id: mailbox_core::MessageId,
        reference: &str,
        has_attachments: bool,
        (to_cc, body_text, attachment_names): (&str, &str, &str),
    ) -> AppResult<bool> {
        let Some(item_id) = state.ews_item_id.as_deref() else {
            return Ok(false);
        };
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        if !Self::publish_ews_body_on(
            &tx,
            message_id,
            item_id,
            state.reference.as_deref(),
            reference,
            has_attachments,
        )? {
            return Ok(false);
        }
        tx.execute(
            "UPDATE messages SET snippet=?2 WHERE id=?1",
            (message_id.to_string(), preview_from_body(body_text)),
        )
        .map_err(|error| storage_error(&error))?;
        Self::write_full_search_document_in_tx(
            &tx,
            state.account_id,
            message_id,
            to_cc,
            body_text,
            attachment_names,
            None,
        )?;
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(true)
    }

    fn write_full_search_document_in_tx(
        tx: &rusqlite::Transaction<'_>,
        account_id: mailbox_core::AccountId,
        message_id: mailbox_core::MessageId,
        to_cc: &str,
        body_text: &str,
        attachment_names: &str,
        expected_ews_cache: Option<(&str, &str)>,
    ) -> AppResult<()> {
        let message_id_str = message_id.to_string();
        let account_id_str = account_id.to_string();
        {
            let mut msg_stmt = tx
                .prepare_cached(
                    "SELECT from_address, from_display_name, subject, snippet
                     FROM messages WHERE id = ?1 AND account_id = ?2
                     AND (?3 IS NULL OR (body_ref=?3 AND ews_item_id=?4 AND body_partial=0))",
                )
                .map_err(|error| storage_error(&error))?;
            let row: Option<(String, Option<String>, String, String)> = msg_stmt
                .query_row(
                    (
                        &message_id_str,
                        &account_id_str,
                        expected_ews_cache.map(|v| v.0),
                        expected_ews_cache.map(|v| v.1),
                    ),
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .optional()
                .map_err(|error| storage_error(&error))?;
            let Some((from_address, from_display, subject_raw, snippet_raw)) = row else {
                return if expected_ews_cache.is_some() {
                    Ok(())
                } else {
                    Err(message_not_found(message_id))
                };
            };
            if expected_ews_cache.is_some()
                && !snippet_raw.trim().is_empty()
                && !mailbox_core::preview::damaged_preview(&snippet_raw)
            {
                return Ok(());
            }

            backfill_body_preview(tx, &message_id_str, &snippet_raw, &subject_raw, body_text)?;

            let mut existing = search_fts::read(tx, &message_id_str)?;
            let [
                old_subject,
                old_body,
                old_sender,
                old_recipients,
                old_attachment,
            ] = existing
                .as_mut()
                .map(|row| std::mem::take(&mut row.columns))
                .unwrap_or_default();

            let subject = if old_subject.is_empty() {
                tokenize_search_text(&subject_raw)
            } else {
                old_subject
            };
            let sender = if old_sender.is_empty() {
                tokenize_search_text(&format_sender_field(from_display.as_deref(), &from_address))
            } else {
                old_sender
            };
            let recipients = if to_cc.trim().is_empty() {
                old_recipients
            } else {
                tokenize_search_list(to_cc)
            };
            let truncated_body = truncate_index_body(body_text);
            let body = if !truncated_body.trim().is_empty() {
                tokenize_search_text(truncated_body)
            } else if !old_body.is_empty() {
                old_body
            } else {
                tokenize_search_text(&snippet_raw)
            };
            let attachment_name = if attachment_names.trim().is_empty() {
                old_attachment
            } else {
                tokenize_search_list(attachment_names)
            };

            let columns = [subject, body, sender, recipients, attachment_name];
            if let Some(mut row) = existing {
                row.columns = columns;
                search_fts::update(tx, &message_id_str, &row)?;
            } else {
                search_fts::insert(tx, &message_id_str, columns.each_ref().map(String::as_str))?;
            }
            super::search_position_repair::clear_gaps(
                tx,
                &message_id_str,
                !truncated_body.trim().is_empty(),
                !to_cc.trim().is_empty(),
                !attachment_names.trim().is_empty(),
            )?;
        }
        Ok(())
    }

    /// 整理全文索引段，适合大批量导入后调用。
    ///
    /// # Errors
    ///
    /// 当 FTS5 optimize 失败时返回 `AppError::Storage`。
    pub fn optimize_search_index(&self) -> AppResult<()> {
        self.conn
            .execute(
                "INSERT INTO search_index(search_index) VALUES('optimize')",
                [],
            )
            .map(|_| ())
            .map_err(|error| storage_error(&error))
    }

    /// 为尚未入 FTS 的本地信封补索引（主题/摘要/发件人），最多 `limit` 封。
    ///
    /// 经索引表 `search_message_rows` 反查缺失索引，避免扫描 `UNINDEXED` 虚表。
    ///
    /// # Errors
    ///
    /// 当 SQL 或 FTS 写入失败时返回 `AppError::Storage`。
    pub fn reindex_missing_search_from_envelopes(&self, limit: u32) -> AppResult<usize> {
        if limit == 0 {
            return Ok(0);
        }
        let mut owned = Vec::new();
        {
            let mut statement = self
                .conn
                .prepare_cached(
                    "
                    SELECT m.id, m.from_address, m.from_display_name, m.subject, m.snippet
                    FROM messages m
                    WHERE NOT EXISTS (
                        SELECT 1 FROM search_message_rows smr WHERE smr.message_id = m.id
                    )
                    ORDER BY COALESCE(m.date_epoch, 0) DESC
                    LIMIT ?1
                    ",
                )
                .map_err(|error| storage_error(&error))?;
            let rows = statement
                .query_map([i64::from(limit)], |row| {
                    Ok((
                        parse_uuid_column(row, 0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                    ))
                })
                .map_err(|error| storage_error(&error))?;
            for row in rows {
                let (id, from_address, from_display, subject, snippet) =
                    row.map_err(|error| storage_error(&error))?;
                let sender = format_sender_field(from_display.as_deref(), &from_address);
                owned.push((id, sender, subject, snippet));
            }
        }
        let documents = owned
            .iter()
            .map(|(id, sender, subject, snippet)| SearchDocument {
                message_id: *id,
                sender,
                recipients: "",
                subject,
                body: snippet,
                attachment_name: "",
            })
            .collect::<Vec<_>>();
        let count = documents.len();
        self.insert_new_message_documents(&documents)?;
        Ok(count)
    }
}

#[cfg(test)]
mod preview_tests {
    use super::preview_from_body;

    #[test]
    fn cached_preview_keeps_current_text_and_ignores_quotes_and_signatures() {
        assert_eq!(
            preview_from_body("  当前\n\n进度  正常\n> quoted\n-- \nsignature"),
            "当前 进度 正常"
        );
        assert_eq!(preview_from_body("\n> old reply\n-- \nname"), "");
        assert_eq!(preview_from_body(&"中".repeat(170)).chars().count(), 160);
    }
}
