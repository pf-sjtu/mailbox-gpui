use crate::*;

impl MailboxStore {
    // ── 邮件统计（只读聚合，不读 blob） ──────────────────────────────

    /// 收件箱日粒度热力图：`special_use=inbox`，按本地日历日（SQLite date 用 UTC epoch 转 YYYY-MM-DD）。
    ///
    /// # Errors
    ///
    /// 查询失败时返回错误。
    pub fn mail_stats_heatmap_inbox(
        &self,
        start_epoch: i64,
        end_epoch: i64,
    ) -> AppResult<Vec<(String, u32)>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT date(
                    COALESCE(messages.date_epoch, CAST(strftime('%s', messages.created_at) AS INTEGER)),
                    'unixepoch', 'localtime'
                ) AS day,
                COUNT(*) AS cnt
                FROM messages
                INNER JOIN folders ON folders.id = messages.folder_id
                WHERE folders.special_use = 'inbox'
                  AND COALESCE(messages.date_epoch, CAST(strftime('%s', messages.created_at) AS INTEGER))
                      >= ?1
                  AND COALESCE(messages.date_epoch, CAST(strftime('%s', messages.created_at) AS INTEGER))
                      < ?2
                GROUP BY day
                ORDER BY day ASC
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map((start_epoch, end_epoch), |row| {
                let day: String = row.get(0)?;
                let cnt: i64 = row.get(1)?;
                Ok((day, u32::try_from(cnt).unwrap_or(u32::MAX)))
            })
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 某日收件箱发件人聚合（含代表性主题）。
    ///
    /// # Errors
    ///
    /// 查询失败时返回错误。
    pub fn mail_stats_day_senders_inbox(
        &self,
        day: &str,
        limit: u32,
    ) -> AppResult<Vec<MailStatsSenderRow>> {
        let limit = limit.max(1);
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT messages.from_address,
                    MAX(messages.from_display_name) AS display_name,
                    COUNT(*) AS cnt,
                    GROUP_CONCAT(messages.subject, '|||') AS subjects
                FROM messages
                INNER JOIN folders ON folders.id = messages.folder_id
                WHERE folders.special_use = 'inbox'
                  AND date(
                    COALESCE(messages.date_epoch, CAST(strftime('%s', messages.created_at) AS INTEGER)),
                    'unixepoch', 'localtime'
                  ) = ?1
                GROUP BY LOWER(messages.from_address)
                ORDER BY cnt DESC, LOWER(messages.from_address) ASC
                LIMIT ?2
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map((day, i64::from(limit)), |row| {
                let address: String = row.get(0)?;
                let display_name: Option<String> = row.get(1)?;
                let cnt: i64 = row.get(2)?;
                let subjects_raw: Option<String> = row.get(3)?;
                let subjects = subjects_raw
                    .unwrap_or_default()
                    .split("|||")
                    .filter(|s| !s.is_empty())
                    .take(5)
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                Ok(MailStatsSenderRow {
                    address,
                    display_name,
                    count: u32::try_from(cnt).unwrap_or(u32::MAX),
                    subjects,
                })
            })
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 宏观统计概览（inbox 语义）。
    ///
    /// # Errors
    ///
    /// 查询失败时返回错误。
    #[allow(clippy::too_many_lines)]
    pub fn mail_stats_overview_inbox(&self, now_epoch: i64) -> AppResult<MailStatsOverview> {
        let week_ago = now_epoch.saturating_sub(7 * 24 * 3600);
        let month_ago = now_epoch.saturating_sub(30 * 24 * 3600);
        let (total, unread, last_7d, last_30d, active_days): (i64, i64, i64, i64, i64) = self
            .conn
            .query_row(
                "
                WITH inbox AS (
                    SELECT m.seen,
                           COALESCE(m.date_epoch, CAST(strftime('%s', m.created_at) AS INTEGER)) AS epoch
                    FROM messages m
                    INNER JOIN folders f ON f.id = m.folder_id
                    WHERE f.special_use = 'inbox'
                )
                SELECT COUNT(*),
                       COUNT(*) FILTER (WHERE seen = 0),
                       COUNT(*) FILTER (WHERE epoch >= ?1),
                       COUNT(*) FILTER (WHERE epoch >= ?2),
                       COUNT(DISTINCT date(epoch, 'unixepoch', 'localtime')) FILTER (WHERE epoch >= ?2)
                FROM inbox
                ",
                [week_ago, month_ago],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
            )
            .map_err(|error| storage_error(&error))?;

        let mut top_statement = self
            .conn
            .prepare(
                "
                SELECT messages.from_address,
                    MAX(messages.from_display_name),
                    COUNT(*) AS cnt
                FROM messages
                INNER JOIN folders ON folders.id = messages.folder_id
                WHERE folders.special_use = 'inbox'
                  AND COALESCE(messages.date_epoch, CAST(strftime('%s', messages.created_at) AS INTEGER))
                      >= ?1
                GROUP BY LOWER(messages.from_address)
                ORDER BY cnt DESC
                LIMIT 8
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let top_senders = top_statement
            .query_map([month_ago], |row| {
                Ok(MailStatsSenderRow {
                    address: row.get(0)?,
                    display_name: row.get(1)?,
                    count: u32::try_from(row.get::<_, i64>(2)?).unwrap_or(u32::MAX),
                    subjects: Vec::new(),
                })
            })
            .map_err(|error| storage_error(&error))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))?;

        let mut domain_statement = self
            .conn
            .prepare(
                "
                SELECT LOWER(
                    CASE
                      WHEN INSTR(messages.from_address, '@') > 0
                      THEN SUBSTR(messages.from_address, INSTR(messages.from_address, '@') + 1)
                      ELSE messages.from_address
                    END
                  ) AS domain,
                  COUNT(*) AS cnt
                FROM messages
                INNER JOIN folders ON folders.id = messages.folder_id
                WHERE folders.special_use = 'inbox'
                  AND COALESCE(messages.date_epoch, CAST(strftime('%s', messages.created_at) AS INTEGER))
                      >= ?1
                GROUP BY domain
                ORDER BY cnt DESC
                LIMIT 8
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let top_domains = domain_statement
            .query_map([month_ago], |row| {
                Ok(MailStatsDomainRow {
                    domain: row.get(0)?,
                    count: u32::try_from(row.get::<_, i64>(1)?).unwrap_or(u32::MAX),
                })
            })
            .map_err(|error| storage_error(&error))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))?;

        Ok(MailStatsOverview {
            total_inbox: u64::try_from(total).unwrap_or(0),
            unread_inbox: u64::try_from(unread).unwrap_or(0),
            last_7d: u64::try_from(last_7d).unwrap_or(0),
            last_30d: u64::try_from(last_30d).unwrap_or(0),
            active_days_30d: u32::try_from(active_days).unwrap_or(0),
            top_senders,
            top_domains,
        })
    }
}
