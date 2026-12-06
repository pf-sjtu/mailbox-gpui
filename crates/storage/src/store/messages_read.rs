use crate::*;

impl MailboxStore {
    /// 列出文件夹内未读邮件 id（用于「全部标为已读」），默认上限 `max_limit`。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn list_unread_message_ids_by_folder(
        &self,
        folder_id: mailbox_core::FolderId,
        max_limit: u32,
    ) -> AppResult<Vec<mailbox_core::MessageId>> {
        let limit = max_limit.clamp(1, 10_000);
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT id
                FROM messages
                WHERE folder_id = ?1 AND seen = 0
                ORDER BY rowid DESC
                LIMIT ?2
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map((folder_id.to_string(), i64::from(limit)), |row| {
                parse_uuid_column(row, 0)
            })
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 列出账户下全部未读邮件 id（跨文件夹）。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn list_unread_message_ids_by_account(
        &self,
        account_id: mailbox_core::AccountId,
        max_limit: u32,
    ) -> AppResult<Vec<mailbox_core::MessageId>> {
        let limit = max_limit.clamp(1, 10_000);
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT id
                FROM messages
                WHERE account_id = ?1 AND seen = 0
                ORDER BY rowid DESC
                LIMIT ?2
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map((account_id.to_string(), i64::from(limit)), |row| {
                parse_uuid_column(row, 0)
            })
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 按文件夹分页列出邮件 id，不加载正文 blob。
    ///
    /// # Errors
    ///
    /// 当分页参数非法或查询失败时返回错误。
    pub fn list_message_ids_by_folder(
        &self,
        folder_id: mailbox_core::FolderId,
        limit: u32,
        offset: u32,
    ) -> AppResult<Vec<mailbox_core::MessageId>> {
        let timer = mailbox_core::Timer::start();
        if limit == 0 {
            timer.record("list.messages", true);
            return Ok(Vec::new());
        }
        let result = (|| -> AppResult<Vec<mailbox_core::MessageId>> {
            let mut statement = self
                .conn
                .prepare(
                    "
                    SELECT id
                    FROM messages
                    WHERE folder_id = ?1
                    ORDER BY pinned DESC,
                        COALESCE(date_epoch, CAST(strftime('%s', created_at) AS INTEGER)) DESC,
                        rowid DESC
                    LIMIT ?2 OFFSET ?3
                    ",
                )
                .map_err(|error| storage_error(&error))?;
            let rows = statement
                .query_map(
                    (folder_id.to_string(), i64::from(limit), i64::from(offset)),
                    |row| parse_uuid_column(row, 0),
                )
                .map_err(|error| storage_error(&error))?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|error| storage_error(&error))
        })();
        timer.record("list.messages", result.is_ok());
        result
    }

    /// 按文件夹分页列出邮件信封，不加载正文 blob。
    ///
    /// # Errors
    ///
    /// 当分页参数非法或查询失败时返回错误。
    pub fn list_message_envelopes_by_folder(
        &self,
        folder_id: mailbox_core::FolderId,
        limit: u32,
        offset: u32,
    ) -> AppResult<Vec<MessageEnvelope>> {
        let timer = mailbox_core::Timer::start();
        if limit == 0 {
            timer.record("list.envelopes", true);
            return Ok(Vec::new());
        }
        let result = (|| -> AppResult<Vec<MessageEnvelope>> {
            let mut statement = self
                .conn
                .prepare(
                    "
                    SELECT id, account_id, folder_id, from_display_name, from_address,
                        subject, snippet, seen, flagged, pinned, has_attachment, date_epoch
                    FROM messages
                    WHERE folder_id = ?1
                    ORDER BY pinned DESC,
                        COALESCE(date_epoch, CAST(strftime('%s', created_at) AS INTEGER)) DESC,
                        rowid DESC
                    LIMIT ?2 OFFSET ?3
                    ",
                )
                .map_err(|error| storage_error(&error))?;
            let rows = statement
                .query_map(
                    (folder_id.to_string(), i64::from(limit), i64::from(offset)),
                    message_envelope_from_row,
                )
                .map_err(|error| storage_error(&error))?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|error| storage_error(&error))
        })();
        timer.record("list.envelopes", result.is_ok());
        result
    }

    /// 多文件夹并集分页信封（父夹 + 子夹场景），排序与单夹一致。
    ///
    /// `folder_ids` 为空时返回空列表。不加载正文 blob。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn list_message_envelopes_by_folders(
        &self,
        folder_ids: &[mailbox_core::FolderId],
        limit: u32,
        offset: u32,
    ) -> AppResult<Vec<MessageEnvelope>> {
        let timer = mailbox_core::Timer::start();
        if limit == 0 || folder_ids.is_empty() {
            timer.record("list.envelopes.multi", true);
            return Ok(Vec::new());
        }
        if folder_ids.len() == 1 {
            let result = self.list_message_envelopes_by_folder(folder_ids[0], limit, offset);
            timer.record("list.envelopes.multi", result.is_ok());
            return result;
        }
        let result = (|| -> AppResult<Vec<MessageEnvelope>> {
            let placeholders = folder_ids
                .iter()
                .enumerate()
                .map(|(i, _)| format!("?{}", i + 1))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!(
                "
                SELECT id, account_id, folder_id, from_display_name, from_address,
                    subject, snippet, seen, flagged, pinned, has_attachment, date_epoch
                FROM messages
                WHERE folder_id IN ({placeholders})
                ORDER BY pinned DESC,
                    COALESCE(date_epoch, CAST(strftime('%s', created_at) AS INTEGER)) DESC,
                    rowid DESC
                LIMIT ?{limit_idx} OFFSET ?{offset_idx}
                ",
                placeholders = placeholders,
                limit_idx = folder_ids.len() + 1,
                offset_idx = folder_ids.len() + 2,
            );
            let mut statement = self
                .conn
                .prepare(&sql)
                .map_err(|error| storage_error(&error))?;
            let mut params: Vec<Box<dyn rusqlite::types::ToSql>> = folder_ids
                .iter()
                .map(|id| Box::new(id.to_string()) as Box<dyn rusqlite::types::ToSql>)
                .collect();
            params.push(Box::new(i64::from(limit)));
            params.push(Box::new(i64::from(offset)));
            let param_refs: Vec<&dyn rusqlite::types::ToSql> =
                params.iter().map(std::convert::AsRef::as_ref).collect();
            let rows = statement
                .query_map(param_refs.as_slice(), message_envelope_from_row)
                .map_err(|error| storage_error(&error))?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|error| storage_error(&error))
        })();
        timer.record("list.envelopes.multi", result.is_ok());
        result
    }

    /// 统一收件箱信封列表（支持分类筛选与 Snooze 显隐），并批量补全分类/OTP/VIP/延后元数据。
    ///
    /// # Errors
    ///
    /// 当数据库查询失败时返回 `AppError::Storage`。
    pub fn list_unified_inbox_envelopes_filtered(
        &self,
        limit: u32,
        offset: u32,
        category: Option<&str>,
        now_epoch_secs: i64,
    ) -> AppResult<Vec<MessageEnvelope>> {
        self.list_unified_inbox_envelopes_view(limit, offset, category, now_epoch_secs, false)
    }

    /// 列出统一收件箱，可在分页前限制为未读。
    ///
    /// # Errors
    ///
    /// 数据库查询失败时返回存储错误。
    pub fn list_unified_inbox_envelopes_view(
        &self,
        limit: u32,
        offset: u32,
        category: Option<&str>,
        now_epoch_secs: i64,
        unread_only: bool,
    ) -> AppResult<Vec<MessageEnvelope>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut params: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
        let filter = build_category_snooze_filter(category, now_epoch_secs, &mut params, 1);
        let limit_idx = params.len() + 1;
        let offset_idx = params.len() + 2;
        params.push(Box::new(i64::from(limit)));
        params.push(Box::new(i64::from(offset)));
        let unread = if unread_only { " AND m.seen = 0" } else { "" };
        let sql = format!(
            "
            SELECT m.id, m.account_id, m.folder_id, m.from_display_name, m.from_address,
                m.subject, m.snippet, m.seen, m.flagged, m.pinned, m.has_attachment, m.date_epoch
            FROM messages m
            INNER JOIN folders f ON f.id = m.folder_id
            WHERE f.special_use = 'inbox' AND ({filter}){unread}
            ORDER BY m.pinned DESC,
                COALESCE(m.date_epoch, CAST(strftime('%s', m.created_at) AS INTEGER)) DESC,
                m.rowid DESC
            LIMIT ?{limit_idx} OFFSET ?{offset_idx}
            "
        );
        let mut envelopes = self.query_envelopes_with_params(&sql, &params)?;
        self.enrich_message_envelopes(&mut envelopes)?;
        Ok(envelopes)
    }

    /// 多文件夹信封列表（支持分类筛选与 Snooze 显隐），并批量补全分类/OTP/VIP/延后元数据。
    ///
    /// # Errors
    ///
    /// 当数据库查询失败时返回 `AppError::Storage`。
    pub fn list_message_envelopes_by_folders_filtered(
        &self,
        folder_ids: &[mailbox_core::FolderId],
        limit: u32,
        offset: u32,
        category: Option<&str>,
        now_epoch_secs: i64,
    ) -> AppResult<Vec<MessageEnvelope>> {
        self.list_message_envelopes_by_folders_view(
            folder_ids,
            limit,
            offset,
            category,
            now_epoch_secs,
            false,
        )
    }

    /// 列出指定文件夹，可在分页前限制为未读。
    ///
    /// # Errors
    ///
    /// 数据库查询失败时返回存储错误。
    pub fn list_message_envelopes_by_folders_view(
        &self,
        folder_ids: &[mailbox_core::FolderId],
        limit: u32,
        offset: u32,
        category: Option<&str>,
        now_epoch_secs: i64,
        unread_only: bool,
    ) -> AppResult<Vec<MessageEnvelope>> {
        if limit == 0 || folder_ids.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = folder_ids
            .iter()
            .enumerate()
            .map(|(i, _)| format!("?{}", i + 1))
            .collect::<Vec<_>>()
            .join(", ");
        let mut params: Vec<Box<dyn rusqlite::types::ToSql>> = folder_ids
            .iter()
            .map(|id| Box::new(id.to_string()) as Box<dyn rusqlite::types::ToSql>)
            .collect();
        let next_idx = params.len() + 1;
        let filter = build_category_snooze_filter(category, now_epoch_secs, &mut params, next_idx);
        let limit_idx = params.len() + 1;
        let offset_idx = params.len() + 2;
        params.push(Box::new(i64::from(limit)));
        params.push(Box::new(i64::from(offset)));
        let unread = if unread_only { " AND m.seen = 0" } else { "" };
        let sql = format!(
            "
            SELECT m.id, m.account_id, m.folder_id, m.from_display_name, m.from_address,
                m.subject, m.snippet, m.seen, m.flagged, m.pinned, m.has_attachment, m.date_epoch
            FROM messages m
            WHERE m.folder_id IN ({placeholders}) AND ({filter}){unread}
            ORDER BY m.pinned DESC,
                COALESCE(m.date_epoch, CAST(strftime('%s', m.created_at) AS INTEGER)) DESC,
                m.rowid DESC
            LIMIT ?{limit_idx} OFFSET ?{offset_idx}
            "
        );
        let mut envelopes = self.query_envelopes_with_params(&sql, &params)?;
        self.enrich_message_envelopes(&mut envelopes)?;
        Ok(envelopes)
    }

    fn query_envelopes_with_params(
        &self,
        sql: &str,
        params: &[Box<dyn rusqlite::types::ToSql>],
    ) -> AppResult<Vec<MessageEnvelope>> {
        let mut stmt = self
            .conn
            .prepare_cached(sql)
            .map_err(|error| storage_error(&error))?;
        let refs: Vec<&dyn rusqlite::types::ToSql> =
            params.iter().map(std::convert::AsRef::as_ref).collect();
        let rows = stmt
            .query_map(refs.as_slice(), message_envelope_from_row)
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }
}

pub(super) fn build_category_snooze_filter(
    category: Option<&str>,
    now_epoch_secs: i64,
    params: &mut Vec<Box<dyn rusqlite::types::ToSql>>,
    start_idx: usize,
) -> String {
    let normalized = category
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    params.push(Box::new(now_epoch_secs));
    match normalized.as_deref() {
        Some("snoozed") => {
            format!("m.snoozed_until_epoch IS NOT NULL AND m.snoozed_until_epoch > ?{start_idx}")
        }
        Some(cat @ ("priority" | "action" | "transactional" | "newsletter" | "screener")) => {
            let cat_idx = start_idx + 1;
            params.push(Box::new(cat.to_owned()));
            format!(
                "(m.snoozed_until_epoch IS NULL OR m.snoozed_until_epoch <= ?{start_idx}) \
                 AND COALESCE(m.category_override, m.category_bucket) = ?{cat_idx}"
            )
        }
        _ => format!("m.snoozed_until_epoch IS NULL OR m.snoozed_until_epoch <= ?{start_idx}"),
    }
}
