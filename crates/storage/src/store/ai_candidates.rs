use super::ai_summaries::EFFECTIVE_IMPORTANCE_SQL;
use crate::*;

/// Inbox + `ImapSmtp` + active 账户的公共筛选片段（`m`/`f`/`a` 别名固定）。
const AI_SCOPE_JOIN: &str = "
    FROM messages m
    JOIN folders f ON f.id = m.folder_id
    JOIN accounts a ON a.id = m.account_id
";
const AI_SCOPE_FILTER: &str =
    "f.special_use = 'inbox' AND a.protocol = 'ImapSmtp' AND a.status = 'active'";

/// 总结阶段的重试预算判定（`failed` 行与 `jev_*` 先验行共用）。
///
/// 固定引用 `?2`（最大尝试次数）与 `?3`（永久错误冷却边界）；
/// `transient_placeholder` 为瞬时错误冷却边界的占位符编号（各调用点参数序号不同）。
///
/// 「从未被 LLM 尝试过」（无 `last_error` 且 `attempts = 0`）**不受冷却约束**：
/// 冷却的本意是重试退避，不该把刚拿到 Jev 先验分的邮件压在队列外一小时。
fn summary_retry_predicate(transient_placeholder: &str) -> String {
    format!(
        "((s.last_error IS NULL AND s.attempts = 0)
        OR s.last_error LIKE 'BODY:%'
        OR s.last_error LIKE 'AI_BODY_TOO_LARGE%'
        OR (s.last_error LIKE 'DEID_%'
            AND s.attempts < {DEID_MAX_ATTEMPTS}
            AND s.updated_at_epoch < {transient_placeholder})
        OR (s.attempts < ?2 AND s.updated_at_epoch < ?3))"
    )
}

/// `BODY:network error%` 类瞬时错误的重试预算（1h 冷却下仍给足机会；
/// 断连类故障在服务端/网络恢复后可自愈，不应三次即永久放弃）。
const BODY_NETWORK_MAX_ATTEMPTS: u32 = 10;

/// `DEID_%` 脱敏网关错误的重试预算：服务拉起/HTP 预热窗口内的
/// degraded/unreachable 属基础设施瞬时态，恢复后应自愈而非判死。
const DEID_MAX_ATTEMPTS: u32 = 10;

/// 瞬时错误（网络断连/超时/脱敏网关）的重试冷却更短：这类故障分钟级
/// 即可恢复，与永久错误共用 1h 冷却会让用户感觉「错了就不再自动跑」。
/// 由调用方传入 `transient_retry_before`（通常 now-300s）。
impl MailboxStore {
    /// 正文下载候选：Inbox 中 `body_ref IS NULL` 且 `date_epoch >= cutoff` 的
    /// `ImapSmtp` + active 账户邮件，按 `date_epoch` 降序。
    ///
    /// `BODY:` 前缀的拉取失败记录受重试约束：`attempts >= max_attempts`
    /// 或冷却期（`updated_at_epoch >= retry_before_epoch`）内不再入选；
    /// 其他状态/错误形态不阻塞正文重试。`body_ref` 以 `ews-item:` 开头的
    /// Exchange 占位引用非 NULL，天然不入选（协议过滤已挡，双保险）。
    ///
    /// # Errors
    ///
    /// 当查询失败或字段非法时返回错误。
    pub fn list_ai_body_candidates(
        &self,
        cutoff_epoch: i64,
        retry_before_epoch: i64,
        transient_retry_before: i64,
        max_attempts: u32,
        limit: u32,
    ) -> AppResult<
        Vec<(
            mailbox_core::MessageId,
            mailbox_core::AccountId,
            mailbox_core::FolderId,
        )>,
    > {
        let sql = format!(
            "
            SELECT m.id, m.account_id, m.folder_id
            {AI_SCOPE_JOIN}
            LEFT JOIN message_ai_summaries s ON s.message_id = m.id
            WHERE {AI_SCOPE_FILTER}
                AND m.body_ref IS NULL
                AND m.date_epoch >= ?1
                AND (
                    s.message_id IS NULL
                    OR s.status <> 'failed'
                    OR s.last_error NOT LIKE 'BODY:%'
                    OR (s.attempts < ?2 AND s.updated_at_epoch < ?3)
                    OR ((s.last_error LIKE 'BODY:network error%'
                            OR s.last_error LIKE 'BODY:%TIMEOUT%')
                        AND s.attempts < {BODY_NETWORK_MAX_ATTEMPTS}
                        AND s.updated_at_epoch < ?5)
                )
            ORDER BY m.date_epoch DESC
            LIMIT ?4
            "
        );
        let mut statement = self
            .conn
            .prepare(&sql)
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map(
                (
                    cutoff_epoch,
                    i64::from(max_attempts),
                    retry_before_epoch,
                    i64::from(limit),
                    transient_retry_before,
                ),
                |row| {
                    Ok((
                        parse_uuid_column(row, 0)?,
                        parse_uuid_column(row, 1)?,
                        parse_uuid_column(row, 2)?,
                    ))
                },
            )
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 总结候选：Inbox、正文已下载、`date_epoch >= cutoff`，且无记录
    /// 或 `failed` 且过了重试冷却期（`attempts < max_attempts`）。按 `date_epoch` 降序。
    ///
    /// `BODY:` 前缀失败（正文拉取遗留）在正文已就位后按新候选处理，
    /// 不消耗 LLM 重试预算；`record_message_ai_failure` 会在阶段切换时重置计数。
    /// `DEID_%` 网关错误按瞬时错误处理：预算放宽且用 `transient_retry_before`
    /// 短冷却。
    ///
    /// # Errors
    ///
    /// 当查询失败或字段非法时返回错误。
    pub fn list_ai_summary_candidates(
        &self,
        cutoff_epoch: i64,
        retry_before_epoch: i64,
        transient_retry_before: i64,
        max_attempts: u32,
        limit: u32,
    ) -> AppResult<Vec<mailbox_core::MessageId>> {
        // 先验行与失败行共用同一套重试预算：Jev 已评分不等于 LLM 已处理。
        let retry = summary_retry_predicate("?5");
        let sql = format!(
            "
            SELECT m.id
            {AI_SCOPE_JOIN}
            LEFT JOIN message_ai_summaries s ON s.message_id = m.id
            WHERE {AI_SCOPE_FILTER}
                AND m.body_ref IS NOT NULL
                AND m.date_epoch >= ?1
                AND (
                    s.message_id IS NULL
                    OR (s.grade_source LIKE 'jev%' AND {retry})
                    OR (s.status = 'failed' AND {retry})
                )
            ORDER BY m.date_epoch DESC
            LIMIT ?4
            "
        );
        let mut statement = self
            .conn
            .prepare(&sql)
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map(
                (
                    cutoff_epoch,
                    i64::from(max_attempts),
                    retry_before_epoch,
                    i64::from(limit),
                    transient_retry_before,
                ),
                |row| parse_uuid_column(row, 0),
            )
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 流水线待办计数：`(待下载正文, 待总结, 已失败)`。
    ///
    /// 「待」口径 = 当前即可被候选查询选中的邮件（`BODY:`/LLM 失败冷却期与
    /// `attempts` 上限与候选查询一致）；「已失败」= 范围内所有 `failed` 记录。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn count_ai_pending(
        &self,
        cutoff_epoch: i64,
        retry_before_epoch: i64,
        transient_retry_before: i64,
        max_attempts: u32,
    ) -> AppResult<(u32, u32, u32)> {
        let retry = summary_retry_predicate("?4");
        let sql = format!(
            "
            SELECT
                (SELECT COUNT(*) {AI_SCOPE_JOIN}
                    LEFT JOIN message_ai_summaries s ON s.message_id = m.id
                    WHERE {AI_SCOPE_FILTER}
                        AND m.body_ref IS NULL AND m.date_epoch >= ?1
                        AND (
                            s.message_id IS NULL
                            OR s.status <> 'failed'
                            OR s.last_error NOT LIKE 'BODY:%'
                            OR (s.attempts < ?2 AND s.updated_at_epoch < ?3)
                            OR ((s.last_error LIKE 'BODY:network error%'
                                    OR s.last_error LIKE 'BODY:%TIMEOUT%')
                                AND s.attempts < {BODY_NETWORK_MAX_ATTEMPTS}
                                AND s.updated_at_epoch < ?4)
                        )),
                (SELECT COUNT(*) {AI_SCOPE_JOIN}
                    LEFT JOIN message_ai_summaries s ON s.message_id = m.id
                    WHERE {AI_SCOPE_FILTER}
                        AND m.body_ref IS NOT NULL AND m.date_epoch >= ?1
                        AND (
                            s.message_id IS NULL
                            OR (s.grade_source LIKE 'jev%' AND {retry})
                            OR (s.status = 'failed' AND {retry})
                        )),
                (SELECT COUNT(*) {AI_SCOPE_JOIN}
                    JOIN message_ai_summaries s ON s.message_id = m.id
                    WHERE {AI_SCOPE_FILTER}
                        AND m.date_epoch >= ?1 AND s.status = 'failed')
            "
        );
        self.conn
            .query_row(
                &sql,
                (
                    cutoff_epoch,
                    i64::from(max_attempts),
                    retry_before_epoch,
                    transient_retry_before,
                ),
                |row| {
                    Ok((
                        u32::try_from(row.get::<_, i64>(0)?).unwrap_or(0),
                        u32::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
                        u32::try_from(row.get::<_, i64>(2)?).unwrap_or(0),
                    ))
                },
            )
            .map_err(|error| storage_error(&error))
    }

    /// 清理候选：Inbox、`status='done'`、未 `reviewed`、有效重要度 <= `threshold`，
    /// 按有效重要度升序、`date_epoch` 降序。单查询同时取回重要度与总结文本。
    ///
    /// Jev 先验行（`grade_source LIKE 'jev_%'`）不参与：它没有文字总结，
    /// 清理面板要把 `summary` 展示给用户，空摘要会让该流程语义残缺。
    ///
    /// # Errors
    ///
    /// 当查询失败或字段非法时返回错误。
    pub fn list_ai_cleanup_candidates(
        &self,
        threshold: u8,
        limit: u32,
    ) -> AppResult<Vec<AiCleanupCandidate>> {
        let sql = format!(
            "
            SELECT m.id, m.account_id, m.folder_id, m.from_display_name, m.from_address,
                m.subject, m.snippet, m.seen, m.flagged, m.pinned, m.has_attachment,
                m.date_epoch, {EFFECTIVE_IMPORTANCE_SQL}, s.summary
            FROM messages m
            JOIN folders f ON f.id = m.folder_id
            JOIN message_ai_summaries s ON s.message_id = m.id
            WHERE f.special_use = 'inbox'
                AND s.status = 'done'
                AND (s.grade_source IS NULL OR s.grade_source NOT LIKE 'jev%')
                AND s.importance IS NOT NULL
                AND s.reviewed = 0
                AND {EFFECTIVE_IMPORTANCE_SQL} <= ?1
            ORDER BY {EFFECTIVE_IMPORTANCE_SQL} ASC, m.date_epoch DESC
            LIMIT ?2
            "
        );
        let mut statement = self
            .conn
            .prepare(&sql)
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map((i64::from(threshold.min(5)), i64::from(limit)), |row| {
                Ok(AiCleanupCandidate {
                    envelope: message_envelope_from_row(row)?,
                    importance: u8::try_from(row.get::<_, i64>(12)?).unwrap_or(0),
                    summary: row.get(13)?,
                })
            })
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 缺日期远端回填候选：`ImapSmtp` + active 账户、`date_epoch IS NULL`
    /// 的邮件（不限文件夹；历史 blob 可能是无 MIME 头的裸 HTML，本地无从
    /// 解析日期，需经正文阶段重拉 HEADER/正文回填）。重试约束同正文候选。
    ///
    /// # Errors
    ///
    /// 当查询失败或字段非法时返回错误。
    pub fn list_ai_missing_date_candidates(
        &self,
        retry_before_epoch: i64,
        transient_retry_before: i64,
        max_attempts: u32,
        limit: u32,
    ) -> AppResult<
        Vec<(
            mailbox_core::MessageId,
            mailbox_core::AccountId,
            mailbox_core::FolderId,
        )>,
    > {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT m.id, m.account_id, m.folder_id
                FROM messages m
                JOIN accounts a ON a.id = m.account_id
                LEFT JOIN message_ai_summaries s ON s.message_id = m.id
                WHERE a.protocol = 'ImapSmtp' AND a.status = 'active'
                    AND m.date_epoch IS NULL
                    AND (
                        s.message_id IS NULL
                        OR s.status <> 'failed'
                        OR s.last_error NOT LIKE 'BODY:%'
                        OR (s.attempts < ?1 AND s.updated_at_epoch < ?2)
                        OR ((s.last_error LIKE 'BODY:network error%'
                                OR s.last_error LIKE 'BODY:%TIMEOUT%')
                            AND s.attempts < ?5
                            AND s.updated_at_epoch < ?4)
                    )
                ORDER BY m.created_at DESC
                LIMIT ?3
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map(
                (
                    i64::from(max_attempts),
                    retry_before_epoch,
                    i64::from(limit),
                    transient_retry_before,
                    i64::from(BODY_NETWORK_MAX_ATTEMPTS),
                ),
                |row| {
                    Ok((
                        parse_uuid_column(row, 0)?,
                        parse_uuid_column(row, 1)?,
                        parse_uuid_column(row, 2)?,
                    ))
                },
            )
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 「立即运行」语义：把仍有重试预算的 `failed` 记录冷却清零
    /// （`updated_at_epoch = 0`），使下轮候选立即重新选中它们。
    /// 瞬时错误预算 10 次、其余 `max_attempts`；已耗尽的记录不动。
    /// 返回被重置的记录数。
    ///
    /// # Errors
    ///
    /// 当更新失败时返回错误。
    pub fn reset_ai_retry_cooldowns(&self, max_attempts: u32) -> AppResult<u32> {
        let sql = format!(
            "
            UPDATE message_ai_summaries
            SET updated_at_epoch = 0
            WHERE status = 'failed'
                AND (
                    (last_error LIKE 'DEID_%'
                        OR last_error LIKE 'BODY:network error%'
                        OR last_error LIKE 'BODY:%TIMEOUT%')
                        AND attempts < {BODY_NETWORK_MAX_ATTEMPTS}
                    OR (last_error NOT LIKE 'DEID_%'
                        AND last_error NOT LIKE 'BODY:network error%'
                        AND last_error NOT LIKE 'BODY:%TIMEOUT%'
                        AND attempts < ?1)
                )
            "
        );
        let changed = self
            .conn
            .execute(&sql, [i64::from(max_attempts)])
            .map_err(|error| storage_error(&error))?;
        u32::try_from(changed)
            .map_err(|_| storage_error(&rusqlite::Error::IntegralValueOutOfRange(0, 0)))
    }

    /// `date_epoch IS NULL` 且有正文 blob 的邮件（启动 heal 用），按行序返回。
    ///
    /// # Errors
    ///
    /// 当查询失败或字段非法时返回错误。
    pub fn list_messages_missing_date_with_body(
        &self,
        limit: u32,
    ) -> AppResult<Vec<(mailbox_core::MessageId, String)>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT id, body_ref
                FROM messages
                WHERE date_epoch IS NULL AND body_ref IS NOT NULL
                LIMIT ?1
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([i64::from(limit)], |row| {
                Ok((parse_uuid_column(row, 0)?, row.get::<_, String>(1)?))
            })
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }
}
