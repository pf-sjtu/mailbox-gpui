use crate::*;

impl MailboxStore {
    /// 用一封邮件的 token 训练贝叶斯模型一个方向（垃圾或正常）。
    ///
    /// 强制双向训练由调用方保证；本方法只累加计数与消息数。
    ///
    /// # Errors
    ///
    /// 当写入失败时返回错误。
    pub fn bayes_train(
        &self,
        account_id: mailbox_core::AccountId,
        tokens: &[String],
        label: BayesLabel,
    ) -> AppResult<()> {
        let (spam_delta, ham_delta) = match label {
            BayesLabel::Spam => (1_i64, 0_i64),
            BayesLabel::Ham => (0_i64, 1_i64),
        };
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        tx.execute(
            "INSERT INTO bayes_meta (account_id, spam_messages, ham_messages)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(account_id) DO UPDATE SET
                spam_messages = spam_messages + ?2,
                ham_messages = ham_messages + ?3",
            params![account_id.to_string(), spam_delta, ham_delta],
        )
        .map_err(|error| storage_error(&error))?;
        for token in tokens {
            tx.execute(
                "INSERT INTO bayes_tokens (account_id, token, spam_count, ham_count)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(account_id, token) DO UPDATE SET
                    spam_count = spam_count + ?3,
                    ham_count = ham_count + ?4",
                params![account_id.to_string(), token, spam_delta, ham_delta],
            )
            .map_err(|error| storage_error(&error))?;
        }
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 加载某账户的贝叶斯模型计数。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn bayes_model(&self, account_id: mailbox_core::AccountId) -> AppResult<BayesTokenCounts> {
        let mut model = BayesTokenCounts::default();
        if let Some((spam_messages, ham_messages)) = self
            .conn
            .query_row(
                "SELECT spam_messages, ham_messages FROM bayes_meta WHERE account_id = ?1",
                [account_id.to_string()],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
            )
            .optional()
            .map_err(|error| storage_error(&error))?
        {
            model.spam_messages = u32::try_from(spam_messages.max(0)).unwrap_or(u32::MAX);
            model.ham_messages = u32::try_from(ham_messages.max(0)).unwrap_or(u32::MAX);
        }
        let mut stmt = self
            .conn
            .prepare("SELECT token, spam_count, ham_count FROM bayes_tokens WHERE account_id = ?1")
            .map_err(|error| storage_error(&error))?;
        let rows = stmt
            .query_map([account_id.to_string()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })
            .map_err(|error| storage_error(&error))?;
        for row in rows {
            let (token, spam, ham) = row.map_err(|error| storage_error(&error))?;
            if spam > 0 {
                model
                    .spam
                    .insert(token.clone(), u32::try_from(spam).unwrap_or(u32::MAX));
            }
            if ham > 0 {
                model
                    .ham
                    .insert(token, u32::try_from(ham).unwrap_or(u32::MAX));
            }
        }
        Ok(model)
    }

    /// 清理某账户 Junk 文件夹中早于 `retention_days` 天的邮件，返回删除数。
    ///
    /// 依据 `messages.created_at` 与 `SQLite` `datetime('now', '-N days')` 比较。
    /// 磁盘 blob 请用 [`Self::delete_special_use_messages_older_than_collect_blobs`]。
    ///
    /// # Errors
    ///
    /// 当写入失败时返回错误。
    pub fn delete_junk_messages_older_than(
        &self,
        account_id: mailbox_core::AccountId,
        retention_days: u32,
    ) -> AppResult<usize> {
        let (n, _) = self.delete_special_use_messages_older_than_collect_blobs(
            account_id,
            "junk",
            retention_days,
        )?;
        Ok(n)
    }

    /// 清理某 `special_use` 文件夹中过期邮件，返回 (删除数, orphan blob refs)。
    ///
    /// # Errors
    ///
    /// 写入失败时返回错误。
    pub fn delete_special_use_messages_older_than_collect_blobs(
        &self,
        account_id: mailbox_core::AccountId,
        special_use: &str,
        retention_days: u32,
    ) -> AppResult<(usize, Vec<String>)> {
        let cutoff = format!("-{retention_days} days");
        let mut candidates = Vec::new();
        {
            let mut statement = self
                .conn
                .prepare(
                    "SELECT body_ref FROM messages
                     WHERE account_id = ?1
                       AND folder_id IN (
                           SELECT id FROM folders
                           WHERE account_id = ?1 AND special_use = ?2
                       )
                       AND created_at < datetime('now', ?3)
                       AND body_ref IS NOT NULL AND body_ref != ''",
                )
                .map_err(|error| storage_error(&error))?;
            let rows = statement
                .query_map(
                    params![account_id.to_string(), special_use, cutoff],
                    |row| row.get::<_, String>(0),
                )
                .map_err(|error| storage_error(&error))?;
            for row in rows {
                candidates.push(row.map_err(|error| storage_error(&error))?);
            }
        }
        {
            let mut statement = self
                .conn
                .prepare(
                    "SELECT a.blob_ref FROM attachments a
                     INNER JOIN messages m ON m.id = a.message_id
                     WHERE m.account_id = ?1
                       AND m.folder_id IN (
                           SELECT id FROM folders
                           WHERE account_id = ?1 AND special_use = ?2
                       )
                       AND m.created_at < datetime('now', ?3)",
                )
                .map_err(|error| storage_error(&error))?;
            let rows = statement
                .query_map(
                    params![account_id.to_string(), special_use, cutoff],
                    |row| row.get::<_, String>(0),
                )
                .map_err(|error| storage_error(&error))?;
            for row in rows {
                candidates.push(row.map_err(|error| storage_error(&error))?);
            }
        }
        candidates.sort();
        candidates.dedup();

        let deleted = self
            .conn
            .execute(
                "DELETE FROM messages
                 WHERE account_id = ?1
                   AND folder_id IN (
                       SELECT id FROM folders
                       WHERE account_id = ?1 AND special_use = ?2
                   )
                   AND created_at < datetime('now', ?3)",
                params![account_id.to_string(), special_use, cutoff],
            )
            .map_err(|error| storage_error(&error))?;
        let orphans = self.filter_orphaned_blob_refs(&candidates)?;
        Ok((deleted, orphans))
    }

    /// 列出某 `special_use` 夹中过期邮件（不删除），供入队服务端删除。
    ///
    /// # Errors
    ///
    /// 查询失败时返回错误。
    pub fn list_special_use_messages_older_than(
        &self,
        account_id: mailbox_core::AccountId,
        special_use: &str,
        retention_days: u32,
    ) -> AppResult<Vec<AgedSpecialUseMessage>> {
        let cutoff = format!("-{retention_days} days");
        let mut statement = self
            .conn
            .prepare(
                "SELECT m.id, m.folder_id, f.path, m.body_ref
                 FROM messages m
                 INNER JOIN folders f ON f.id = m.folder_id
                 WHERE m.account_id = ?1
                   AND f.account_id = ?1
                   AND f.special_use = ?2
                   AND m.created_at < datetime('now', ?3)",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map(
                params![account_id.to_string(), special_use, cutoff],
                |row| {
                    Ok(AgedSpecialUseMessage {
                        message_id: parse_uuid_column(row, 0)?,
                        folder_id: parse_uuid_column(row, 1)?,
                        folder_path: row.get(2)?,
                        body_ref: row.get(3)?,
                    })
                },
            )
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 覆盖 `messages.created_at`（测试把邮件拨到保留期之外）。
    ///
    /// # Errors
    ///
    /// 邮件不存在或写入失败时返回错误。
    pub fn set_message_created_at(
        &self,
        message_id: mailbox_core::MessageId,
        created_at: &str,
    ) -> AppResult<()> {
        let changed = self
            .conn
            .execute(
                "UPDATE messages SET created_at = ?2 WHERE id = ?1",
                params![message_id.to_string(), created_at],
            )
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(message_not_found(message_id));
        }
        Ok(())
    }
}
