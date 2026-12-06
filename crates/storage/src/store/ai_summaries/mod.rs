//! AI 总结、Jev 评分候选与多级分类/延后存储实现。

mod classify;
mod envelopes;
mod jev;
#[cfg(test)]
mod tests;

use crate::*;

impl MailboxStore {
    /// 写入/覆盖单封邮件 AI 总结成功结果。
    ///
    /// `status='done'`、`attempts+1`、清空 `last_error`；保留已有
    /// `importance_adjust` / `reviewed`（用户决定不被新评分覆盖）。
    ///
    /// # Errors
    ///
    /// 当写入失败时返回 `AppError::Storage`。
    pub fn upsert_message_ai_summary(
        &self,
        message_id: mailbox_core::MessageId,
        summary: &str,
        importance: u8,
        model: Option<&str>,
        truncated: bool,
        now: i64,
    ) -> AppResult<()> {
        self.upsert_message_ai_summary_with_optional_importance(
            message_id,
            summary,
            Some(importance),
            model,
            truncated,
            now,
        )
    }

    /// 写入总结，缺失重要度时保留 NULL，避免将未知评分用于清理。
    ///
    /// # Errors
    ///
    /// 当写入失败时返回 `AppError::Storage`。
    pub fn upsert_message_ai_summary_with_optional_importance(
        &self,
        message_id: mailbox_core::MessageId,
        summary: &str,
        importance: Option<u8>,
        model: Option<&str>,
        truncated: bool,
        now: i64,
    ) -> AppResult<()> {
        self.conn
            .execute(
                "
                INSERT INTO message_ai_summaries (
                    message_id, status, summary, importance, grade_source, model, truncated,
                    attempts, updated_at_epoch
                )
                VALUES (?1, 'done', ?2, ?3, 'llm', ?4, ?5, 1, ?6)
                ON CONFLICT(message_id) DO UPDATE SET
                    status = 'done',
                    summary = excluded.summary,
                    importance = excluded.importance,
                    grade_source = 'llm',
                    model = excluded.model,
                    truncated = excluded.truncated,
                    attempts = message_ai_summaries.attempts + 1,
                    last_error = NULL,
                    updated_at_epoch = excluded.updated_at_epoch
                ",
                (
                    message_id.to_string(),
                    summary,
                    importance.map(|grade| i64::from(grade.min(5))),
                    model,
                    i64::from(truncated),
                    now,
                ),
            )
            .map(|_| ())
            .map_err(|error| storage_error(&error))
    }

    /// 记录一次流水线失败：`status='failed'`、`attempts+1`；不存在则插入。
    ///
    /// # Errors
    ///
    /// 当写入失败时返回 `AppError::Storage`。
    pub fn record_message_ai_failure(
        &self,
        message_id: mailbox_core::MessageId,
        error: &str,
        now: i64,
    ) -> AppResult<()> {
        self.conn
            .execute(
                "
                INSERT INTO message_ai_summaries (message_id, status, attempts, last_error, updated_at_epoch)
                VALUES (?1, 'failed', 1, ?2, ?3)
                ON CONFLICT(message_id) DO UPDATE SET
                    status = CASE
                        WHEN message_ai_summaries.grade_source LIKE 'jev_%' THEN 'done'
                        ELSE 'failed'
                    END,
                    attempts = CASE
                        WHEN (message_ai_summaries.last_error LIKE 'BODY:%')
                             = (excluded.last_error LIKE 'BODY:%')
                        THEN message_ai_summaries.attempts + 1
                        ELSE 1
                    END,
                    last_error = excluded.last_error,
                    updated_at_epoch = excluded.updated_at_epoch
                ",
                (message_id.to_string(), error, now),
            )
            .map(|_| ())
            .map_err(|error| storage_error(&error))
    }

    /// 读取单封邮件的 AI 总结记录。
    ///
    /// # Errors
    ///
    /// 当查询失败或字段非法时返回错误。
    pub fn message_ai_summary(
        &self,
        message_id: mailbox_core::MessageId,
    ) -> AppResult<Option<MessageAiSummaryRecord>> {
        self.conn
            .query_row(
                "
                SELECT message_id, status, summary, importance, importance_adjust,
                    reviewed, model, grade_source, truncated, attempts, last_error,
                    updated_at_epoch
                FROM message_ai_summaries
                WHERE message_id = ?1
                ",
                [message_id.to_string()],
                message_ai_summary_from_row,
            )
            .optional()
            .map_err(|error| storage_error(&error))
    }

    /// 批量返回邮件 ID → 有效重要度（仅 `status='done'`）。分块 IN，每块 ≤500。
    ///
    /// # Errors
    ///
    /// 当查询失败或字段非法时返回错误。
    pub fn importance_by_message_ids(
        &self,
        message_ids: &[mailbox_core::MessageId],
    ) -> AppResult<HashMap<mailbox_core::MessageId, u8>> {
        let mut result = HashMap::new();
        for chunk in message_ids.chunks(500) {
            let placeholders = chunk
                .iter()
                .enumerate()
                .map(|(index, _)| format!("?{}", index + 1))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!(
                "
                SELECT message_id, {EFFECTIVE_IMPORTANCE_SQL}
                FROM message_ai_summaries s
                WHERE s.status = 'done' AND s.importance IS NOT NULL
                    AND s.message_id IN ({placeholders})
                "
            );
            let mut statement = self
                .conn
                .prepare(&sql)
                .map_err(|error| storage_error(&error))?;
            let params: Vec<String> = chunk.iter().map(ToString::to_string).collect();
            let rows = statement
                .query_map(params_from_iter(params.iter()), |row| {
                    Ok((
                        parse_uuid_column(row, 0)?,
                        u8::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
                    ))
                })
                .map_err(|error| storage_error(&error))?;
            for row in rows {
                let (id, importance) = row.map_err(|error| storage_error(&error))?;
                result.insert(id, importance);
            }
        }
        Ok(result)
    }

    /// 批量返回线程 ID → 组内最大有效重要度（仅 `done` 行参与）。
    ///
    /// # Errors
    ///
    /// 当查询失败或字段非法时返回错误。
    pub fn max_importance_by_thread_ids(
        &self,
        thread_ids: &[mailbox_core::ThreadId],
    ) -> AppResult<HashMap<mailbox_core::ThreadId, u8>> {
        let mut result = HashMap::new();
        for chunk in thread_ids.chunks(500) {
            let placeholders = chunk
                .iter()
                .enumerate()
                .map(|(index, _)| format!("?{}", index + 1))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!(
                "
                SELECT m.thread_id, MAX({EFFECTIVE_IMPORTANCE_SQL})
                FROM messages m
                JOIN message_ai_summaries s ON s.message_id = m.id AND s.status = 'done'
                WHERE s.importance IS NOT NULL AND m.thread_id IN ({placeholders})
                GROUP BY m.thread_id
                "
            );
            let mut statement = self
                .conn
                .prepare(&sql)
                .map_err(|error| storage_error(&error))?;
            let params: Vec<String> = chunk.iter().map(ToString::to_string).collect();
            let rows = statement
                .query_map(params_from_iter(params.iter()), |row| {
                    Ok((
                        parse_uuid_column(row, 0)?,
                        u8::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
                    ))
                })
                .map_err(|error| storage_error(&error))?;
            for row in rows {
                let (id, importance) = row.map_err(|error| storage_error(&error))?;
                result.insert(id, importance);
            }
        }
        Ok(result)
    }

    /// 调整重要度加分并写入 `reviewed` 标记。
    ///
    /// # Errors
    ///
    /// 当记录不存在或写入失败时返回错误。
    pub fn adjust_message_importance(
        &self,
        message_id: mailbox_core::MessageId,
        delta: i32,
        reviewed: bool,
    ) -> AppResult<()> {
        let changed = self
            .conn
            .execute(
                "
                UPDATE message_ai_summaries
                SET importance_adjust = importance_adjust + ?1,
                    reviewed = ?2
                WHERE message_id = ?3
                ",
                (
                    i64::from(delta),
                    i64::from(reviewed),
                    message_id.to_string(),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(message_not_found(message_id));
        }
        Ok(())
    }

    /// 写入正文 blob 引用并标记是否为「仅文本部分」合成体。
    ///
    /// # Errors
    ///
    /// 当邮件不存在或更新失败时返回错误。
    pub fn set_message_body_ref_partial(
        &self,
        message_id: mailbox_core::MessageId,
        body_ref: &str,
        partial: bool,
    ) -> AppResult<()> {
        let changed = self
            .conn
            .execute(
                "UPDATE messages SET body_ref = ?1, body_partial = ?2 WHERE id = ?3",
                (body_ref, i64::from(partial), message_id.to_string()),
            )
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(message_not_found(message_id));
        }
        Ok(())
    }

    /// 返回阅读器可用于纯文本预览的本地 `IMAP` 轻正文引用。
    ///
    /// # Errors
    /// 当查询失败时返回存储错误。
    pub fn cached_imap_partial_body_ref(
        &self,
        message_id: mailbox_core::MessageId,
    ) -> AppResult<Option<String>> {
        self.conn
            .query_row(
                "SELECT m.body_ref FROM messages m JOIN accounts a ON a.id = m.account_id
                 WHERE m.id = ?1 AND a.protocol = 'ImapSmtp' AND m.body_partial <> 0
                   AND m.body_ref IS NOT NULL",
                [message_id.to_string()],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| storage_error(&error))
    }

    /// 读取正文引用与 partial 标记。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn message_body_ref_state(
        &self,
        message_id: mailbox_core::MessageId,
    ) -> AppResult<Option<(String, bool)>> {
        self.conn
            .query_row(
                "SELECT body_ref, body_partial FROM messages WHERE id = ?1",
                [message_id.to_string()],
                |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, i64>(1).unwrap_or(0) != 0,
                    ))
                },
            )
            .map_err(|error| storage_error(&error))
            .map(|state: (Option<String>, bool)| state.0.map(|r| (r, state.1)))
    }

    /// 更新 `has_attachment`（正文/BODYSTRUCTURE 拉取后回填真实值）。
    ///
    /// # Errors
    ///
    /// 当邮件不存在或更新失败时返回错误。
    pub fn update_message_has_attachment(
        &self,
        message_id: mailbox_core::MessageId,
        has_attachment: bool,
    ) -> AppResult<()> {
        let changed = self
            .conn
            .execute(
                "UPDATE messages SET has_attachment = ?1 WHERE id = ?2",
                (i64::from(has_attachment), message_id.to_string()),
            )
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(message_not_found(message_id));
        }
        Ok(())
    }
}

/// AI 分级有效重要度的 SQL 表达式（done 行：`clamp(importance + adjust, 0, 5)`）。
pub(crate) const EFFECTIVE_IMPORTANCE_SQL: &str =
    "MIN(5, MAX(0, s.importance + s.importance_adjust))";

pub(crate) fn message_ai_summary_from_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<MessageAiSummaryRecord> {
    Ok(MessageAiSummaryRecord {
        message_id: parse_uuid_column(row, 0)?,
        status: row.get(1)?,
        summary: row.get(2)?,
        importance: row
            .get::<_, Option<i64>>(3)?
            .map(|v| u8::try_from(v).unwrap_or(0)),
        importance_adjust: i32::try_from(row.get::<_, i64>(4)?).unwrap_or(0),
        reviewed: row.get::<_, i64>(5)? != 0,
        model: row.get(6)?,
        grade_source: row.get(7)?,
        truncated: row.get::<_, i64>(8)? != 0,
        attempts: u32::try_from(row.get::<_, i64>(9)?).unwrap_or(0),
        last_error: row.get(10)?,
        updated_at_epoch: row.get(11)?,
    })
}
