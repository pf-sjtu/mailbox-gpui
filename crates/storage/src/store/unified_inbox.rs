use crate::*;

impl MailboxStore {
    /// 按发件人域名统计收信次数（给定时间窗与账户）。
    ///
    /// # Errors
    ///
    /// 查询失败时返回错误。
    pub fn count_messages_by_sender_domain(
        &self,
        account_ids: &[mailbox_core::AccountId],
        since_epoch: i64,
    ) -> AppResult<std::collections::HashMap<String, u32>> {
        if account_ids.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let placeholders = account_ids
            .iter()
            .enumerate()
            .map(|(i, _)| format!("?{}", i + 1))
            .collect::<Vec<_>>()
            .join(", ");
        let since_idx = account_ids.len() + 1;
        let sql = format!(
            "
            SELECT LOWER(
                CASE
                  WHEN INSTR(from_address, '@') > 0
                  THEN SUBSTR(from_address, INSTR(from_address, '@') + 1)
                  ELSE from_address
                END
              ) AS domain,
              COUNT(*) AS cnt
            FROM messages
            WHERE account_id IN ({placeholders})
              AND COALESCE(date_epoch, CAST(strftime('%s', created_at) AS INTEGER)) >= ?{since_idx}
            GROUP BY domain
            "
        );
        let mut statement = self
            .conn
            .prepare(&sql)
            .map_err(|error| storage_error(&error))?;
        let mut params: Vec<Box<dyn rusqlite::types::ToSql>> = account_ids
            .iter()
            .map(|id| Box::new(id.to_string()) as Box<dyn rusqlite::types::ToSql>)
            .collect();
        params.push(Box::new(since_epoch));
        let param_refs: Vec<&dyn rusqlite::types::ToSql> =
            params.iter().map(std::convert::AsRef::as_ref).collect();
        let rows = statement
            .query_map(param_refs.as_slice(), |row| {
                let domain: String = row.get(0)?;
                let cnt: i64 = row.get(1)?;
                Ok((domain, u32::try_from(cnt).unwrap_or(u32::MAX)))
            })
            .map_err(|error| storage_error(&error))?;
        let mut map = std::collections::HashMap::new();
        for row in rows {
            let (domain, cnt) = row.map_err(|error| storage_error(&error))?;
            map.insert(domain, cnt);
        }
        Ok(map)
    }

    /// 跨账户聚合所有收件箱信封，不加载正文 blob。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn list_unified_inbox_envelopes(
        &self,
        limit: u32,
        offset: u32,
    ) -> AppResult<Vec<MessageEnvelope>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut statement = self
            .conn
            .prepare_cached(
                "
                SELECT messages.id, messages.account_id, messages.folder_id,
                    messages.from_display_name, messages.from_address,
                    messages.subject, messages.snippet, messages.seen,
                    messages.flagged, messages.pinned, messages.has_attachment,
                    messages.date_epoch
                FROM messages
                INNER JOIN folders ON folders.id = messages.folder_id
                WHERE folders.special_use = 'inbox'
                ORDER BY messages.pinned DESC,
                    COALESCE(messages.date_epoch, CAST(strftime('%s', messages.created_at) AS INTEGER)) DESC,
                    messages.rowid DESC
                LIMIT ?1 OFFSET ?2
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map(
                (i64::from(limit), i64::from(offset)),
                message_envelope_from_row,
            )
            .map_err(|error| storage_error(&error))?;

        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 收件箱 AI 总结候选：`inbox`+`junk` 内「近 7 个日历日未读」∪「近 24h 全部（已读+未读）」。
    /// 排除草稿/发件箱/垃圾箱等其它 `special_use`。
    ///
    /// 按时间升序返回（便于 LLM 上下文），最多 `limit` 条。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn list_inbox_summary_candidates(
        &self,
        week_start_epoch: i64,
        since_24h_epoch: i64,
        limit: u32,
    ) -> AppResult<Vec<MessageEnvelope>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let mut statement = self
            .conn
            .prepare_cached(
                "
                SELECT messages.id, messages.account_id, messages.folder_id,
                    messages.from_display_name, messages.from_address,
                    messages.subject, messages.snippet, messages.seen,
                    messages.flagged, messages.pinned, messages.has_attachment,
                    messages.date_epoch
                FROM messages
                INNER JOIN folders ON folders.id = messages.folder_id
                WHERE folders.special_use IN ('inbox', 'junk')
                  AND (
                    (messages.seen = 0 AND COALESCE(
                        messages.date_epoch,
                        CAST(strftime('%s', messages.created_at) AS INTEGER)
                    ) >= ?1)
                    OR
                    (COALESCE(
                        messages.date_epoch,
                        CAST(strftime('%s', messages.created_at) AS INTEGER)
                    ) >= ?2)
                  )
                ORDER BY COALESCE(
                    messages.date_epoch,
                    CAST(strftime('%s', messages.created_at) AS INTEGER)
                ) ASC,
                    messages.rowid ASC
                LIMIT ?3
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map(
                (week_start_epoch, since_24h_epoch, i64::from(limit)),
                message_envelope_from_row,
            )
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 统计 inbox+junk 中落在 week 窗口内的未读数量（集合 A）。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn count_inbox_unread_in_window(&self, week_start_epoch: i64) -> AppResult<u32> {
        let mut statement = self
            .conn
            .prepare_cached(
                "
                SELECT COUNT(*)
                FROM messages
                INNER JOIN folders ON folders.id = messages.folder_id
                WHERE folders.special_use IN ('inbox', 'junk')
                  AND messages.seen = 0
                  AND COALESCE(
                      messages.date_epoch,
                      CAST(strftime('%s', messages.created_at) AS INTEGER)
                  ) >= ?1
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let count: i64 = statement
            .query_row([week_start_epoch], |row| row.get(0))
            .map_err(|error| storage_error(&error))?;
        Ok(u32::try_from(count.max(0)).unwrap_or(u32::MAX))
    }

    /// 统计 inbox+junk 中 `since_epoch` 以来全部邮件数（集合 B：24h 口径）。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn count_inbox_messages_since(&self, since_epoch: i64) -> AppResult<u32> {
        let mut statement = self
            .conn
            .prepare_cached(
                "
                SELECT COUNT(*)
                FROM messages
                INNER JOIN folders ON folders.id = messages.folder_id
                WHERE folders.special_use IN ('inbox', 'junk')
                  AND COALESCE(
                      messages.date_epoch,
                      CAST(strftime('%s', messages.created_at) AS INTEGER)
                  ) >= ?1
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let count: i64 = statement
            .query_row([since_epoch], |row| row.get(0))
            .map_err(|error| storage_error(&error))?;
        Ok(u32::try_from(count.max(0)).unwrap_or(u32::MAX))
    }

    /// 是否存在 inbox/junk 邮件在 `since_epoch` 之后入库（用于「摘要是否最新」）。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn inbox_has_delivery_after(&self, since_epoch: i64) -> AppResult<bool> {
        let mut statement = self
            .conn
            .prepare_cached(
                "
                SELECT EXISTS(
                    SELECT 1
                    FROM messages
                    INNER JOIN folders ON folders.id = messages.folder_id
                    WHERE folders.special_use IN ('inbox', 'junk')
                      AND CAST(strftime('%s', messages.created_at) AS INTEGER) > ?1
                )
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let found: i64 = statement
            .query_row([since_epoch], |row| row.get(0))
            .map_err(|error| storage_error(&error))?;
        Ok(found != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mailbox_core::{
        Account, AccountStatus, AuthType, EmailAddress, Folder, MessageEnvelope, ProtocolKind,
        SpecialUse,
    };
    use uuid::Uuid;

    fn seed_message(store: &MailboxStore, subject: &str, snippet: &str) -> (Uuid, Uuid) {
        let (account_id, folder_id, message_id) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        store
            .insert_account(&Account {
                id: account_id,
                email: "owner@example.com".into(),
                display_name: "Owner".into(),
                protocol: ProtocolKind::ImapSmtp,
                auth_type: AuthType::Password,
                status: AccountStatus::Active,
            })
            .expect("account");
        store
            .insert_folder(&Folder {
                id: folder_id,
                account_id,
                name: "Inbox".into(),
                path: "INBOX".into(),
                special_use: Some(SpecialUse::Inbox),
                subscribed: true,
                parent_id: None,
            })
            .expect("folder");
        store
            .insert_message_envelope(&MessageEnvelope {
                id: message_id,
                account_id,
                folder_id,
                from: EmailAddress {
                    display_name: Some("Alice".into()),
                    address: "alice@example.com".into(),
                },
                subject: subject.into(),
                snippet: snippet.into(),
                seen: false,
                flagged: false,
                pinned: false,
                has_attachment: false,
                date_epoch: Some(1_700_000_000),
                thread_id: None,
                rfc_message_id: None,
                in_reply_to: None,
                snoozed_until_epoch: None,
                category_bucket: None,
                sub_kind: None,
                extracted_code: None,
                is_vip: false,
            })
            .expect("message");
        (account_id, message_id)
    }

    #[test]
    fn indexing_cached_body_persists_missing_preview_without_overwriting_protocol_preview() {
        let store = MailboxStore::open(":memory:").unwrap();
        for (previous, expected) in [
            ("", "正文摘要"),
            ("信封主题", "正文摘要"),
            ("协议预览", "协议预览"),
        ] {
            let (account_id, message_id) = seed_message(&store, "信封主题", previous);
            store
                .upsert_search_document_full(
                    account_id,
                    message_id,
                    "",
                    "正文摘要\n> 引用\n-- \n签名",
                    "",
                )
                .unwrap();
            assert_eq!(
                store.message_envelope(message_id).unwrap().snippet,
                expected
            );
        }
    }

    #[test]
    fn reindex_and_upsert_full_preserve_existing_columns_and_truncate_64k() {
        let store = MailboxStore::open(":memory:").expect("store");
        let (account_id, message_id) = seed_message(&store, "季度对账单", "初始摘要");
        assert_eq!(
            store
                .reindex_missing_search_from_envelopes(10)
                .expect("reindex 1"),
            1
        );
        assert_eq!(
            store
                .reindex_missing_search_from_envelopes(10)
                .expect("reindex 2"),
            0
        );

        let body = format!("合同正文前面关键词 {} tailonlykeyword", "中".repeat(25_000));
        store
            .upsert_search_document_full(
                account_id,
                message_id,
                "bob@example.com carol@example.com",
                &body,
                "budget_2026.xlsx",
            )
            .expect("upsert full");
        for kw in [
            "季度对账单",
            "alice@example.com",
            "carol@example.com",
            "budget_2026.xlsx",
            "合同正文前面关键词",
        ] {
            assert_eq!(store.search_messages(kw).expect(kw), vec![message_id]);
        }
        assert!(
            store
                .search_messages("tailonlykeyword")
                .expect("truncated tail")
                .is_empty()
        );

        store
            .upsert_search_document_full(account_id, message_id, "", "更新后的正文关键词", "")
            .expect("upsert preserve");
        for kw in [
            "carol@example.com",
            "budget_2026.xlsx",
            "更新后的正文关键词",
        ] {
            assert_eq!(store.search_messages(kw).expect(kw), vec![message_id]);
        }
    }
}
