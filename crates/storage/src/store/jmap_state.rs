use crate::*;

impl MailboxStore {
    /// 按稳定 JMAP 文件夹 ID 合并重命名，保留本地订阅与邮件外键。
    ///
    /// # Errors
    ///
    /// 数据库写入失败时返回错误。
    pub fn upsert_jmap_sync_folder(&self, folder: &Folder) -> AppResult<Folder> {
        let updated = self
            .conn
            .execute(
                "UPDATE folders SET path=?2,name=?3,special_use=?4 WHERE id=?1 AND account_id=?5",
                (
                    folder.id.to_string(),
                    &folder.path,
                    &folder.name,
                    folder.special_use.map(SpecialUse::as_str),
                    folder.account_id.to_string(),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        if updated == 0 {
            self.upsert_remote_folder(folder)
        } else {
            self.folder_by_id(folder.id)
        }
    }

    /// 读取生产同步的引导进度。没有进度表示账户尚需建立完整基线。
    ///
    /// # Errors
    ///
    /// 无法读取数据库时返回错误。
    pub fn jmap_bootstrap_state(
        &self,
        account_id: mailbox_core::AccountId,
    ) -> AppResult<Option<String>> {
        self.conn
            .query_row(
                "SELECT bootstrap_json FROM jmap_account_states WHERE account_id=?1",
                [account_id.to_string()],
                |row| row.get(0),
            )
            .optional()
            .map(Option::flatten)
            .map_err(|error| storage_error(&error))
    }

    /// 返回上一轮存在、但本次完整 JMAP 清单未覆盖的邮件。
    ///
    /// # Errors
    ///
    /// 查询失败时返回存储错误。
    pub fn jmap_stale_email_page(
        &self,
        account_id: mailbox_core::AccountId,
        generation: &str,
    ) -> AppResult<Vec<String>> {
        let mut statement = self
            .conn
            .prepare_cached(
                "SELECT email_id FROM jmap_message_ids
             WHERE account_id=?1 AND bootstrap_generation IS NOT ?2
             ORDER BY email_id LIMIT 100",
            )
            .map_err(|error| storage_error(&error))?;
        statement
            .query_map((account_id.to_string(), generation), |row| row.get(0))
            .map_err(|error| storage_error(&error))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 提交生产同步的一页新增、更新、删除及断点。
    ///
    /// # Errors
    ///
    /// 入库、索引、删除或断点更新失败时整页回滚。
    pub fn commit_jmap_sync_page(
        &self,
        state: &JmapAccountState,
        messages: &[(MessageEnvelope, JmapMessageMapping)],
        destroyed: &[String],
        bootstrap_json: Option<&str>,
        generation: Option<&str>,
    ) -> AppResult<(usize, Vec<String>)> {
        self.commit_jmap_sync_page_with_references(
            state,
            messages,
            destroyed,
            bootstrap_json,
            generation,
            &[],
        )
    }

    /// 生产分页的 RFC References 与邮件、同步断点同事务提交。
    ///
    /// # Errors
    /// 任一写入失败时整页回滚。
    #[allow(clippy::too_many_arguments)]
    pub fn commit_jmap_sync_page_with_references(
        &self,
        state: &JmapAccountState,
        messages: &[(MessageEnvelope, JmapMessageMapping)],
        destroyed: &[String],
        bootstrap_json: Option<&str>,
        generation: Option<&str>,
        references: &[(mailbox_core::MessageId, String)],
    ) -> AppResult<(usize, Vec<String>)> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        let mut inserted = 0;
        let mut refs = Vec::new();
        let references: HashMap<_, _> = references
            .iter()
            .map(|(id, refs)| (*id, refs.as_str()))
            .collect();
        for (message, mapping) in messages {
            inserted += usize::from(self.upsert_jmap_sync_message(
                &tx,
                message,
                mapping,
                generation,
                references.get(&message.id).copied(),
            )?);
        }
        for remote_id in destroyed {
            let Some(message_id) = self.message_id_by_jmap_email(state.account_id, remote_id)?
            else {
                continue;
            };
            if let Some(mapping) = self.jmap_mapping_by_message_id(message_id)?
                && self.protocol_remote_message_change_allowed(
                    state.account_id,
                    mapping.folder_id,
                    message_id,
                    true,
                )?
            {
                refs.extend(self.message_blob_refs(message_id)?);
                tx.execute(
                    "DELETE FROM search_message_rows WHERE message_id=?1",
                    [message_id.to_string()],
                )
                .map_err(|error| storage_error(&error))?;
                tx.execute("DELETE FROM messages WHERE id=?1", [message_id.to_string()])
                    .map_err(|error| storage_error(&error))?;
            } else {
                self.delete_jmap_message_mapping(message_id)?;
            }
        }
        self.upsert_jmap_account_state(state)?;
        if let Some(bootstrap_json) = bootstrap_json {
            tx.execute(
                "UPDATE jmap_account_states SET bootstrap_json=?2 WHERE account_id=?1",
                (state.account_id.to_string(), bootstrap_json),
            )
            .map_err(|error| storage_error(&error))?;
        }
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok((inserted, self.filter_orphaned_blob_refs(&refs)?))
    }

    fn upsert_jmap_sync_message(
        &self,
        tx: &rusqlite::Transaction<'_>,
        message: &MessageEnvelope,
        mapping: &JmapMessageMapping,
        generation: Option<&str>,
        references: Option<&str>,
    ) -> AppResult<bool> {
        let previous = self.jmap_mapping_by_message_id(message.id)?;
        let id = message.id.to_string();
        let inserted = match self.message_envelope(message.id) {
            Ok(_) => {
                if message.rfc_message_id.is_some()
                    || message.in_reply_to.is_some()
                    || references.is_some()
                {
                    Self::update_message_threading_headers_in_tx(
                        tx,
                        message.id,
                        message.rfc_message_id.as_deref(),
                        message.in_reply_to.as_deref(),
                        references,
                    )?;
                }
                false
            }
            Err(AppError::NotFound { .. }) => {
                Self::insert_message_envelope_with_references_in_tx(
                    tx, message, false, references,
                )?;
                true
            }
            Err(error) => return Err(error),
        };
        // 保留正在回放的本地覆盖，仍将远端对象计入本次扫描覆盖。
        if let Some(previous) = &previous
            && self.protocol_remote_message_change_allowed(
                message.account_id,
                previous.folder_id,
                message.id,
                false,
            )?
        {
            tx.execute(
                "UPDATE messages SET folder_id=?2, seen=?3, flagged=?4, has_attachment=?5
                 WHERE id=?1",
                (
                    &id,
                    message.folder_id.to_string(),
                    message.seen,
                    message.flagged,
                    message.has_attachment,
                ),
            )
            .map_err(|error| storage_error(&error))?;
        }
        let current_folder = self.message_envelope(message.id)?.folder_id.to_string();
        tx.execute(
            "INSERT INTO jmap_message_ids(account_id, folder_id, message_id, email_id, bootstrap_generation)
             VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(account_id,email_id) DO UPDATE SET folder_id=excluded.folder_id,
                bootstrap_generation=COALESCE(excluded.bootstrap_generation, bootstrap_generation)",
            (message.account_id.to_string(), current_folder, &id, &mapping.email_id, generation),
        ).map_err(|error| storage_error(&error))?;
        if inserted {
            Self::index_message_document_in_tx(
                tx,
                &SearchDocument {
                    message_id: message.id,
                    sender: &message.from.address,
                    recipients: "",
                    subject: &message.subject,
                    body: &message.snippet,
                    attachment_name: "",
                },
            )?;
        }
        Ok(inserted)
    }

    /// 读取账户级 JMAP 同步 state。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。账户尚无 state 时返回 `Ok(None)`。
    pub fn jmap_account_state(
        &self,
        account_id: mailbox_core::AccountId,
    ) -> AppResult<Option<JmapAccountState>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT mailbox_state, email_state, error_json
                FROM jmap_account_states
                WHERE account_id = ?1
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let mut rows = statement
            .query([account_id.to_string()])
            .map_err(|error| storage_error(&error))?;
        if let Some(row) = rows.next().map_err(|error| storage_error(&error))? {
            Ok(Some(JmapAccountState {
                account_id,
                mailbox_state: row.get(0).map_err(|error| storage_error(&error))?,
                email_state: row.get(1).map_err(|error| storage_error(&error))?,
                error_json: row.get(2).map_err(|error| storage_error(&error))?,
            }))
        } else {
            Ok(None)
        }
    }

    /// 新增或更新账户级 JMAP 同步 state。
    ///
    /// # Errors
    ///
    /// 当账户不存在或写入失败时返回错误。
    pub fn upsert_jmap_account_state(&self, state: &JmapAccountState) -> AppResult<()> {
        self.conn
            .execute(
                "
                INSERT INTO jmap_account_states (
                    account_id, mailbox_state, email_state, last_synced_at, error_json
                )
                VALUES (?1, ?2, ?3, CURRENT_TIMESTAMP, ?4)
                ON CONFLICT(account_id) DO UPDATE SET
                    mailbox_state = COALESCE(excluded.mailbox_state, mailbox_state),
                    email_state = COALESCE(excluded.email_state, email_state),
                    last_synced_at = CURRENT_TIMESTAMP,
                    error_json = excluded.error_json
                ",
                (
                    state.account_id.to_string(),
                    state.mailbox_state.as_deref(),
                    state.email_state.as_deref(),
                    state.error_json.as_deref(),
                ),
            )
            .map(|_| ())
            .map_err(|error| storage_error(&error))
    }

    /// 根据 JMAP `Email` id 反查本地消息 ID。
    ///
    /// # Errors
    ///
    /// 当查询失败或 UUID 非法时返回错误。
    pub fn message_id_by_jmap_email(
        &self,
        account_id: mailbox_core::AccountId,
        email_id: &str,
    ) -> AppResult<Option<mailbox_core::MessageId>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT message_id
                FROM jmap_message_ids
                WHERE account_id = ?1 AND email_id = ?2
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let mut rows = statement
            .query((account_id.to_string(), email_id))
            .map_err(|error| storage_error(&error))?;
        if let Some(row) = rows.next().map_err(|error| storage_error(&error))? {
            Ok(Some(
                parse_uuid_column(row, 0).map_err(|error| storage_error(&error))?,
            ))
        } else {
            Ok(None)
        }
    }

    /// 根据本地消息 ID 查询 JMAP `Email` id 映射。
    ///
    /// # Errors
    ///
    /// 当查询失败或 UUID 非法时返回错误。
    pub fn jmap_mapping_by_message_id(
        &self,
        message_id: mailbox_core::MessageId,
    ) -> AppResult<Option<JmapMessageMapping>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT account_id, folder_id, message_id, email_id
                FROM jmap_message_ids
                WHERE message_id = ?1
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let mut rows = statement
            .query([message_id.to_string()])
            .map_err(|error| storage_error(&error))?;
        if let Some(row) = rows.next().map_err(|error| storage_error(&error))? {
            jmap_message_mapping_from_row(row)
                .map(Some)
                .map_err(|error| storage_error(&error))
        } else {
            Ok(None)
        }
    }

    /// 列出某 JMAP 文件夹的全部本地 email id 映射。
    ///
    /// # Errors
    ///
    /// 当查询失败或 UUID 非法时返回错误。
    pub fn jmap_mappings_by_folder(
        &self,
        account_id: mailbox_core::AccountId,
        folder_id: mailbox_core::FolderId,
    ) -> AppResult<Vec<JmapMessageMapping>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT account_id, folder_id, message_id, email_id
                FROM jmap_message_ids
                WHERE account_id = ?1 AND folder_id = ?2
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map((account_id.to_string(), folder_id.to_string()), |row| {
                jmap_message_mapping_from_row(row)
            })
            .map_err(|error| storage_error(&error))?;
        let mut mappings = Vec::new();
        for row in rows {
            mappings.push(row.map_err(|error| storage_error(&error))?);
        }
        Ok(mappings)
    }

    /// 删除单封本地消息的 JMAP email id 映射。
    ///
    /// # Errors
    ///
    /// 当删除失败时返回错误。消息没有映射时视为成功。
    pub fn delete_jmap_message_mapping(
        &self,
        message_id: mailbox_core::MessageId,
    ) -> AppResult<()> {
        self.conn
            .execute(
                "DELETE FROM jmap_message_ids WHERE message_id = ?1",
                [message_id.to_string()],
            )
            .map(|_| ())
            .map_err(|error| storage_error(&error))
    }

    /// 在单事务内提交一批 JMAP 信封、email id 映射与账户级 state。
    ///
    /// 与 IMAP 路径一致，保证「游标已前移但邮件未入库」不会发生：
    /// 信封、映射与 state 要么一起提交，要么一起回滚。
    ///
    /// # Errors
    ///
    /// 当账户不存在或写入失败时返回错误。
    pub fn commit_jmap_envelope_batch(
        &self,
        state: &JmapAccountState,
        messages: &[(MessageEnvelope, JmapMessageMapping)],
    ) -> AppResult<()> {
        self.commit_jmap_envelope_batch_with_references(state, messages, &[])
    }

    /// 原子保存 RFC References、信封、映射与游标；旧调用方缺省没有 References。
    ///
    /// # Errors
    /// 任一写入失败时整批回滚。
    pub fn commit_jmap_envelope_batch_with_references(
        &self,
        state: &JmapAccountState,
        messages: &[(MessageEnvelope, JmapMessageMapping)],
        references: &[(mailbox_core::MessageId, String)],
    ) -> AppResult<()> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        let references: std::collections::HashMap<_, _> = references
            .iter()
            .map(|(id, refs)| (*id, refs.as_str()))
            .collect();
        for (message, mapping) in messages {
            let references = references.get(&message.id).copied();
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM messages WHERE id=?1)",
                    [message.id.to_string()],
                    |r| r.get(0),
                )
                .map_err(|e| storage_error(&e))?;
            if !exists {
                Self::insert_message_envelope_with_references_in_tx(
                    &tx, message, false, references,
                )?;
            } else if message.rfc_message_id.is_some()
                || message.in_reply_to.is_some()
                || references.is_some()
            {
                Self::update_message_threading_headers_in_tx(
                    &tx,
                    message.id,
                    message.rfc_message_id.as_deref(),
                    message.in_reply_to.as_deref(),
                    references,
                )?;
            }
            tx.execute(
                "
                INSERT INTO jmap_message_ids (
                    account_id, folder_id, message_id, email_id
                )
                VALUES (?1, ?2, ?3, ?4)
                ON CONFLICT(account_id, email_id) DO UPDATE SET
                    folder_id = excluded.folder_id,
                    message_id = excluded.message_id
                ",
                (
                    mapping.account_id.to_string(),
                    mapping.folder_id.to_string(),
                    mapping.message_id.to_string(),
                    &mapping.email_id,
                ),
            )
            .map_err(|error| storage_error(&error))?;
        }
        tx.execute(
            "
            INSERT INTO jmap_account_states (
                account_id, mailbox_state, email_state, last_synced_at, error_json
            )
            VALUES (?1, ?2, ?3, CURRENT_TIMESTAMP, ?4)
            ON CONFLICT(account_id) DO UPDATE SET
                mailbox_state = COALESCE(excluded.mailbox_state, mailbox_state),
                email_state = COALESCE(excluded.email_state, email_state),
                last_synced_at = CURRENT_TIMESTAMP,
                error_json = excluded.error_json
            ",
            (
                state.account_id.to_string(),
                state.mailbox_state.as_deref(),
                state.email_state.as_deref(),
                state.error_json.as_deref(),
            ),
        )
        .map_err(|error| storage_error(&error))?;
        tx.commit().map_err(|error| storage_error(&error))
    }
}
