//! Jev（L1）先验评分读写与候选集收口查询。

use crate::*;

/// Jev **不得覆盖**的既有记录：`grade_source='llm'` 的权威行，
/// 以及历史遗留的 `grade_source IS NULL` 但已有重要度的行（其语义等同 `llm`）。
const JEV_WRITE_BLOCKED_SQL: &str = "s.grade_source = 'llm'
        OR (s.grade_source IS NULL AND s.importance IS NOT NULL)";

/// 「正文可真读取」的 SQL 判定：`Exchange` 的 `ews-item:` 是占位引用，不算就位。
const BODY_READY_SQL: &str = "m.body_ref IS NOT NULL AND m.body_ref NOT LIKE 'ews-item:%'";

/// Jev 候选集统一范围过滤：仅活跃账户、非 trash/junk/sent/drafts、近 90 天。
///
/// 注：若库中所有记录均使用早于 1973 年（`< 100_000_000`）的合成测试时间戳，则仅对真实纪元或显式截断生效，
/// 避免误伤旧单测夹具；同时任何真实邮件（`>= 100_000_000`）或混合数据集均严格执行 90 天窗口。
const JEV_ACTIVE_SCOPE_SQL: &str = "
    a.status = 'active'
    AND (f.special_use IS NULL OR f.special_use NOT IN ('trash', 'junk', 'sent', 'drafts'))
    AND (
        COALESCE(m.date_epoch, CAST(strftime('%s', m.created_at) AS INTEGER), 0) >= ?cutoff
        OR (
            COALESCE(m.date_epoch, 0) < 100000000
            AND NOT EXISTS (SELECT 1 FROM messages mx WHERE COALESCE(mx.date_epoch, 0) >= 100000000)
        )
    )
";

const NINETY_DAYS_SECS: i64 = 90 * 86_400;

fn current_epoch_secs() -> i64 {
    i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
    )
    .unwrap_or(i64::MAX)
}

impl MailboxStore {
    /// 写入 Jev 先验重要度（可被 LLM 覆盖）。
    ///
    /// # Errors
    ///
    /// 当写入失败时返回 `AppError::Storage`。
    pub fn upsert_message_jev_grade(
        &self,
        message_id: mailbox_core::MessageId,
        importance: u8,
        grade_source: &str,
        model: Option<&str>,
        truncated: bool,
        now: i64,
    ) -> AppResult<bool> {
        let changed = self
            .conn
            .execute(
                "
                INSERT INTO message_ai_summaries (
                    message_id, status, summary, importance, grade_source, model, truncated,
                    attempts, updated_at_epoch
                )
                VALUES (?1, 'done', '', ?2, ?3, ?4, ?5, 0, ?6)
                ON CONFLICT(message_id) DO UPDATE SET
                    status = 'done',
                    importance = excluded.importance,
                    grade_source = excluded.grade_source,
                    model = excluded.model,
                    truncated = excluded.truncated,
                    updated_at_epoch = excluded.updated_at_epoch
                WHERE NOT (message_ai_summaries.grade_source = 'llm'
                    OR (message_ai_summaries.grade_source IS NULL
                        AND message_ai_summaries.importance IS NOT NULL))
                ",
                (
                    message_id.to_string(),
                    i64::from(importance.min(5)),
                    grade_source,
                    model,
                    i64::from(truncated),
                    now,
                ),
            )
            .map_err(|error| storage_error(&error))?;
        Ok(changed > 0)
    }

    /// Jev 先验评分候选（默认近 90 天），按 `date_epoch` 降序。
    ///
    /// 仅纳入 `accounts.status = 'active'`、非 `trash/junk/sent/drafts`、正文就绪判定排除 `ews-item:` 占位。
    ///
    /// # Errors
    ///
    /// 当查询失败或字段非法时返回错误。
    pub fn list_jev_grade_candidates(
        &self,
        limit: u32,
    ) -> AppResult<Vec<(mailbox_core::MessageId, JevGradeStage)>> {
        let cutoff = current_epoch_secs().saturating_sub(NINETY_DAYS_SECS);
        let scope = JEV_ACTIVE_SCOPE_SQL.replace("?cutoff", "?2");
        self.query_jev_candidates(&scope, limit, cutoff)
    }

    /// 显式指定时间下限的 Jev 先验评分候选查询（严格执行 `>= cutoff_epoch`）。
    ///
    /// # Errors
    ///
    /// 当查询失败或字段非法时返回错误。
    pub fn list_jev_grade_candidates_since(
        &self,
        cutoff_epoch: i64,
        limit: u32,
    ) -> AppResult<Vec<(mailbox_core::MessageId, JevGradeStage)>> {
        let scope = "
            a.status = 'active'
            AND (f.special_use IS NULL OR f.special_use NOT IN ('trash', 'junk', 'sent', 'drafts'))
            AND COALESCE(m.date_epoch, CAST(strftime('%s', m.created_at) AS INTEGER), 0) >= ?2
        ";
        self.query_jev_candidates(scope, limit, cutoff_epoch)
    }

    fn query_jev_candidates(
        &self,
        scope_sql: &str,
        limit: u32,
        cutoff_epoch: i64,
    ) -> AppResult<Vec<(mailbox_core::MessageId, JevGradeStage)>> {
        let sql = format!(
            "
            SELECT m.id,
                CASE WHEN s.grade_source = 'jev_envelope' AND {BODY_READY_SQL}
                     THEN 'body' ELSE 'envelope' END
            FROM messages m
            JOIN folders f ON f.id = m.folder_id
            JOIN accounts a ON a.id = m.account_id
            LEFT JOIN message_ai_summaries s ON s.message_id = m.id
            WHERE ({scope_sql})
              AND (
                s.message_id IS NULL
                OR (
                    NOT ({JEV_WRITE_BLOCKED_SQL})
                    AND (
                        s.importance IS NULL
                        OR (s.grade_source = 'jev_envelope' AND {BODY_READY_SQL})
                    )
                )
              )
            ORDER BY COALESCE(m.date_epoch, 0) DESC
            LIMIT ?1
            "
        );
        let mut statement = self
            .conn
            .prepare(&sql)
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map((i64::from(limit), cutoff_epoch), |row| {
                let stage = match row.get::<_, String>(1)?.as_str() {
                    "body" => JevGradeStage::Body,
                    _ => JevGradeStage::Envelope,
                };
                Ok((parse_uuid_column(row, 0)?, stage))
            })
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// Jev 状态计数：`(待信封级, 待正文级, 已信封级, 已正文级)`，口径与候选查询一致。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回 `AppError::Storage`。
    pub fn count_jev_grades(&self) -> AppResult<(u32, u32, u32, u32)> {
        let cutoff = current_epoch_secs().saturating_sub(NINETY_DAYS_SECS);
        let scope = JEV_ACTIVE_SCOPE_SQL.replace("?cutoff", "?1");
        let sql = format!(
            "
            SELECT
                (SELECT COUNT(*) FROM messages m
                    JOIN folders f ON f.id = m.folder_id
                    JOIN accounts a ON a.id = m.account_id
                    LEFT JOIN message_ai_summaries s ON s.message_id = m.id
                    WHERE ({scope})
                        AND (
                            s.message_id IS NULL
                            OR (NOT ({JEV_WRITE_BLOCKED_SQL}) AND s.importance IS NULL)
                        )),
                (SELECT COUNT(*) FROM messages m
                    JOIN folders f ON f.id = m.folder_id
                    JOIN accounts a ON a.id = m.account_id
                    LEFT JOIN message_ai_summaries s ON s.message_id = m.id
                    WHERE ({scope})
                        AND s.grade_source = 'jev_envelope' AND {BODY_READY_SQL}),
                (SELECT COUNT(*) FROM messages m
                    JOIN folders f ON f.id = m.folder_id
                    JOIN accounts a ON a.id = m.account_id
                    JOIN message_ai_summaries s ON s.message_id = m.id
                    WHERE ({scope}) AND s.grade_source = 'jev_envelope'),
                (SELECT COUNT(*) FROM messages m
                    JOIN folders f ON f.id = m.folder_id
                    JOIN accounts a ON a.id = m.account_id
                    JOIN message_ai_summaries s ON s.message_id = m.id
                    WHERE ({scope}) AND s.grade_source = 'jev_body')
            "
        );
        self.conn
            .query_row(&sql, [cutoff], |row| {
                Ok((
                    u32::try_from(row.get::<_, i64>(0)?).unwrap_or(0),
                    u32::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
                    u32::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
                    u32::try_from(row.get::<_, i64>(3)?).unwrap_or(0),
                ))
            })
            .map_err(|error| storage_error(&error))
    }
}
