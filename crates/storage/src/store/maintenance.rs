use crate::*;

impl MailboxStore {
    /// 读取历史主题修复进度，并取主键顺序的一批邮件。
    /// `None` 表示全部处理完成，空批次表示需提交完成标记。
    ///
    /// # Errors
    ///
    /// 查询失败时返回存储错误。
    pub fn next_subject_repair_batch(
        &self,
        limit: u32,
    ) -> AppResult<Option<Vec<(String, String)>>> {
        let progress = self.conn.query_row(
            "SELECT cursor, completed FROM startup_repair_progress WHERE kind = 'encoded_subject_v2'",
            [],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?)),
        ).optional().map_err(|error| storage_error(&error))?;
        let (cursor, completed) = progress.unwrap_or_default();
        if completed {
            return Ok(None);
        }
        let mut statement = self
            .conn
            .prepare_cached("SELECT id, subject FROM messages WHERE id > ?1 ORDER BY id LIMIT ?2")
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map((cursor, limit), |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map(Some)
            .map_err(|error| storage_error(&error))
    }

    /// 原子提交本批主题更新、搜索索引与续跑位置。
    ///
    /// # Errors
    ///
    /// 写入失败时返回存储错误。
    pub fn commit_subject_repair_batch(
        &self,
        updates: Vec<(String, String, String)>,
        cursor: Option<&str>,
    ) -> AppResult<usize> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(|error| storage_error(&error))?;
        let mut count = 0;
        for (id, previous, subject) in updates {
            let changed = tx
                .execute(
                    "UPDATE messages SET subject = ?1, thread_subject = ?4 WHERE id = ?2 AND subject = ?3",
                    (&subject, &id, previous, super::threads_inbox::thread_subject_key(&subject)),
                )
                .map_err(|error| storage_error(&error))?;
            if changed != 0 {
                if let Some(mut row) = super::search_fts::read(&tx, &id)? {
                    row.columns[0] = tokenize_search_text(&subject);
                    super::search_fts::update(&tx, &id, &row)?;
                }
                count += changed;
            }
        }
        tx.execute(
            "INSERT INTO startup_repair_progress(kind, cursor, completed)
             VALUES ('encoded_subject_v2', ?1, ?2)
             ON CONFLICT(kind) DO UPDATE SET cursor=excluded.cursor, completed=excluded.completed",
            (cursor.unwrap_or_default(), cursor.is_none()),
        )
        .map_err(|error| storage_error(&error))?;
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(count)
    }

    /// 历史日期修复按稳定主键续扫，在无更多候选时由提交端重置游标。
    ///
    /// # Errors
    ///
    /// 查询失败时返回存储错误。
    pub fn next_date_repair_batch(&self, limit: u32) -> AppResult<Vec<(String, String)>> {
        let cursor = self
            .conn
            .query_row(
                "SELECT cursor FROM startup_repair_progress WHERE kind = 'mime_date_v1'",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|error| storage_error(&error))?
            .unwrap_or_default();
        let mut statement = self
            .conn
            .prepare_cached(
                "SELECT id, body_ref FROM messages
             WHERE id > ?1 AND date_epoch IS NULL AND body_ref != '' AND body_partial = 0
             ORDER BY id LIMIT ?2",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map((cursor, limit), |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 只更新日期仍缺失且正文版本一致的记录，并保存续跑位置。
    ///
    /// # Errors
    ///
    /// 写入失败时整批回滚。
    pub fn commit_date_repair_batch(
        &self,
        updates: Vec<(String, String, i64)>,
        cursor: &str,
    ) -> AppResult<usize> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(|error| storage_error(&error))?;
        let mut count = 0;
        for (id, body_ref, epoch) in updates {
            count += tx.execute(
                "UPDATE messages SET date_epoch = ?1 WHERE id = ?2 AND body_ref = ?3 AND date_epoch IS NULL",
                (epoch, id, body_ref),
            ).map_err(|error| storage_error(&error))?;
        }
        tx.execute(
            "INSERT INTO startup_repair_progress(kind, cursor, completed) VALUES ('mime_date_v1', ?1, 0)
             ON CONFLICT(kind) DO UPDATE SET cursor = excluded.cursor",
            [cursor],
        ).map_err(|error| storage_error(&error))?;
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(count)
    }

    /// 分批撤销旧版将入库时间写入邮件日期的兜底，原子保存续扫位置。
    /// `None` 表示本次历史修复已扫完；`Some(0)` 表示本批无命中，仍需续扫。
    ///
    /// # Errors
    ///
    /// 读取或写入失败时整批回滚。
    pub fn revert_created_at_backfilled_dates_batch(&self, limit: u32) -> AppResult<Option<usize>> {
        const KIND: &str = "created_at_date_fallback_v1";
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(|error| storage_error(&error))?;
        let (cursor, completed): (String, bool) = tx
            .query_row(
                "SELECT cursor, completed FROM startup_repair_progress WHERE kind = ?1",
                [KIND],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|error| storage_error(&error))?
            .unwrap_or_default();
        if completed {
            return Ok(None);
        }
        let batch = {
            let mut statement = tx
                .prepare_cached(
                    "SELECT s.message_id,
                            s.status = 'failed' AND COALESCE(s.last_error LIKE 'BODY:%', 0)
                            AND EXISTS (
                                SELECT 1 FROM messages m WHERE m.id = s.message_id
                                  AND m.date_epoch = CAST(strftime('%s', m.created_at) AS INTEGER)
                            )
                     FROM message_ai_summaries s WHERE s.message_id > ?1
                     ORDER BY s.message_id LIMIT ?2",
                )
                .map_err(|error| storage_error(&error))?;
            let rows = statement
                .query_map((cursor.as_str(), limit.max(1)), |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?))
                })
                .map_err(|error| storage_error(&error))?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|error| storage_error(&error))?
        };
        let mut reverted = 0;
        let mut polluted = batch.iter().filter(|(_, polluted)| *polluted).peekable();
        if let Some((first_id, _)) = polluted.peek() {
            // 原有 MIME 游标可能已越过本批重新变为缺日期的邮件。
            tx.execute(
                "UPDATE startup_repair_progress
                 SET cursor = COALESCE((SELECT max(id) FROM messages WHERE id < ?1), '')
                 WHERE kind = 'mime_date_v1' AND cursor >= ?1",
                [first_id],
            )
            .map_err(|error| storage_error(&error))?;
            let mut reset_date = tx
                .prepare_cached("UPDATE messages SET date_epoch = NULL WHERE id = ?1")
                .map_err(|error| storage_error(&error))?;
            let mut reset_attempts = tx
                .prepare_cached(
                    "UPDATE message_ai_summaries SET attempts = 0, updated_at_epoch = 0
                     WHERE message_id = ?1",
                )
                .map_err(|error| storage_error(&error))?;
            for (id, _) in polluted {
                reverted += reset_date
                    .execute([id])
                    .map_err(|error| storage_error(&error))?;
                reset_attempts
                    .execute([id])
                    .map_err(|error| storage_error(&error))?;
            }
        }
        let next = batch.last().map(|(id, _)| id.as_str());
        tx.execute(
            "INSERT INTO startup_repair_progress(kind, cursor, completed) VALUES (?1, ?2, ?3)
             ON CONFLICT(kind) DO UPDATE SET cursor = excluded.cursor, completed = excluded.completed",
            (KIND, next.unwrap_or(&cursor), next.is_none()),
        )
        .map_err(|error| storage_error(&error))?;
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(next.map(|_| reverted))
    }

    /// 自愈历史文件夹展示元数据:
    /// 1) `name` 仍是 IMAP modified UTF-7 线协议形态(如 `&XfJT0ZAB-`)的行解码为可读名;
    /// 2) `special_use IS NULL` 的行用(解码后)名字重跑命名启发式回填。
    ///
    /// 两者都是启发式上线前同步落库的残留;账户凭据失效时无法靠重同步纠正,
    /// 必须在 migrate 自愈。`path` 保留线协议原始形态,不动。
    pub(crate) fn heal_folder_display_metadata(&self) -> AppResult<()> {
        let rows: Vec<(String, String, Option<String>)> = {
            let mut statement = self
                .conn
                .prepare(
                    "SELECT id, name, special_use FROM folders
                        WHERE name LIKE '%&%' OR special_use IS NULL",
                )
                .map_err(|error| storage_error(&error))?;
            let mapped = statement
                .query_map([], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get::<_, Option<String>>(2)?))
                })
                .map_err(|error| storage_error(&error))?;
            mapped
                .collect::<Result<_, _>>()
                .map_err(|error| storage_error(&error))?
        };
        for (id, name, special_use) in rows {
            let decoded = mailbox_core::decode_imap_utf7(&name);
            let inferred = if special_use.is_none() {
                mailbox_core::special_use_from_mailbox_name(&decoded)
                    .map(mailbox_core::SpecialUse::as_str)
            } else {
                None
            };
            if decoded == name && inferred.is_none() {
                continue;
            }
            self.conn
                .execute(
                    "UPDATE folders SET name = ?2, special_use = COALESCE(special_use, ?3)
                        WHERE id = ?1",
                    (&id, &decoded, inferred),
                )
                .map_err(|error| storage_error(&error))?;
        }
        Ok(())
    }

    /// 有 `body_ref` 的邮件数。
    ///
    /// # Errors
    ///
    /// 查询失败时返回错误。
    pub fn messages_with_body_count(&self) -> AppResult<u32> {
        let count: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM messages
                 WHERE body_ref IS NOT NULL AND body_ref != ''",
                [],
                |row| row.get(0),
            )
            .map_err(|error| storage_error(&error))?;
        u32::try_from(count).map_err(|error| AppError::Storage {
            code: "COUNT_OVERFLOW".to_owned(),
            message: error.to_string(),
            retryable: false,
        })
    }

    /// 回写当前可回写的 WAL 帧，不等待其他数据库连接。
    ///
    /// # Errors
    ///
    /// pragma 失败时返回错误。
    pub fn wal_checkpoint_passive(&self) -> AppResult<WalCheckpoint> {
        self.wal_checkpoint("PRAGMA wal_checkpoint(PASSIVE)")
    }

    /// 尝试缩小 WAL 文件。若需等待其他读写连接，立即报告 busy。
    ///
    /// # Errors
    ///
    /// pragma 失败时返回错误。
    pub fn wal_checkpoint_truncate(&self) -> AppResult<WalCheckpoint> {
        self.conn
            .busy_timeout(std::time::Duration::ZERO)
            .map_err(|error| storage_error(&error))?;
        let result = self.wal_checkpoint("PRAGMA wal_checkpoint(TRUNCATE)");
        self.conn
            .busy_timeout(DEFAULT_BUSY_TIMEOUT)
            .map_err(|error| storage_error(&error))?;
        result
    }

    fn wal_checkpoint(&self, pragma: &str) -> AppResult<WalCheckpoint> {
        self.conn
            .query_row(pragma, [], |row| {
                Ok(WalCheckpoint {
                    busy: row.get::<_, i64>(0)? != 0,
                    log_frames: row.get(1)?,
                    checkpointed_frames: row.get(2)?,
                })
            })
            .map_err(|error| storage_error(&error))
    }

    /// 判断表是否存在。
    ///
    /// # Errors
    ///
    /// 当查询 `sqlite_master` 失败时返回 `AppError::Storage`。
    pub fn table_exists(&self, table_name: &str) -> AppResult<bool> {
        self.conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
                [table_name],
                |row| row.get::<_, bool>(0),
            )
            .map_err(|error| storage_error(&error))
    }

    /// 返回当前最高 schema 版本。
    ///
    /// # Errors
    ///
    /// 当迁移表读取失败时返回 `AppError::Storage`。
    pub fn schema_version(&self) -> AppResult<u32> {
        self.conn
            .query_row(
                "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
                [],
                |row| row.get::<_, u32>(0),
            )
            .map_err(|error| storage_error(&error))
    }

    /// 返回邮件数量。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回 `AppError::Storage`。
    pub fn message_count(&self) -> AppResult<u32> {
        self.count_rows("messages")
    }

    /// 返回附件数量。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回 `AppError::Storage`。
    pub fn attachment_count(&self) -> AppResult<u32> {
        self.count_rows("attachments")
    }

    pub(crate) fn count_rows(&self, table_name: &str) -> AppResult<u32> {
        let sql = format!("SELECT COUNT(*) FROM {table_name}");
        self.conn
            .query_row(&sql, [], |row| row.get::<_, u32>(0))
            .map_err(|error| storage_error(&error))
    }

    pub(crate) fn backfill_message_thread_ids(&self) -> AppResult<()> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT id, account_id, subject, from_address
                FROM messages
                WHERE thread_id IS NULL OR thread_id = ''
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    parse_uuid_column(row, 0)?,
                    parse_uuid_column(row, 1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })
            .map_err(|error| storage_error(&error))?;
        let pending = rows
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))?;
        drop(statement);

        for (message_id, account_id, subject, from_address) in pending {
            let thread_id = compute_thread_id(account_id, &subject, &from_address);
            self.conn
                .execute(
                    "UPDATE messages SET thread_id = ?1 WHERE id = ?2",
                    (thread_id.to_string(), message_id.to_string()),
                )
                .map_err(|error| storage_error(&error))?;
        }
        Ok(())
    }
}
