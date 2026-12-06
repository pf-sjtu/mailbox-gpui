use crate::store::outbox::insert_outbox_operation_in_tx;
use crate::store::thread_references::refresh_thread_references;
use crate::store::threads_inbox::thread_subject_key;
use crate::*;

impl MailboxStore {
    /// 新增邮件信封元数据。
    ///
    /// # Errors
    ///
    /// 当所属账户/文件夹不存在或写入失败时返回 `AppError::Storage`。
    pub fn insert_message_envelope(&self, message: &MessageEnvelope) -> AppResult<()> {
        self.insert_message_envelope_with_delivery(message, false)
    }

    /// 插入一封信封并在同一事务内生成 Inbox 新投递通知 intent。
    pub fn insert_message_envelope_with_delivery(
        &self,
        message: &MessageEnvelope,
        is_new_delivery: bool,
    ) -> AppResult<()> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        Self::insert_message_envelope_in_tx(&tx, message, is_new_delivery)?;
        tx.commit().map_err(|error| storage_error(&error))
    }

    pub(super) fn insert_message_envelope_in_tx(
        tx: &rusqlite::Transaction<'_>,
        message: &MessageEnvelope,
        is_new_delivery: bool,
    ) -> AppResult<()> {
        Self::insert_message_envelope_with_references_in_tx(tx, message, is_new_delivery, None)
    }

    pub(super) fn insert_message_envelope_with_references_in_tx(
        tx: &rusqlite::Transaction<'_>,
        message: &MessageEnvelope,
        is_new_delivery: bool,
        references: Option<&str>,
    ) -> AppResult<()> {
        let (thread_id, norm_mid, norm_reply, norm_refs) =
            crate::store::threads_inbox::resolve_and_merge_thread_in_tx(
                tx,
                message.account_id,
                &message.subject,
                &message.from.address,
                message.thread_id,
                message.rfc_message_id.as_deref(),
                message.in_reply_to.as_deref(),
                references,
            )?;
        let inserted = tx
            .execute(
                "
                INSERT INTO messages (
                    id, account_id, folder_id, from_display_name, from_address,
                    subject, snippet, seen, flagged, pinned, thread_id, has_attachment,
                    date_epoch, rfc_message_id, in_reply_to, references_ids, thread_subject
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
                ",
                rusqlite::params![
                    message.id.to_string(),
                    message.account_id.to_string(),
                    message.folder_id.to_string(),
                    message.from.display_name.as_deref(),
                    &message.from.address,
                    &message.subject,
                    &message.snippet,
                    i64::from(message.seen),
                    i64::from(message.flagged),
                    i64::from(message.pinned),
                    thread_id.to_string(),
                    i64::from(message.has_attachment),
                    message.date_epoch,
                    norm_mid.as_deref(),
                    norm_reply.as_deref(),
                    norm_refs.as_deref(),
                    thread_subject_key(&message.subject),
                ],
            )
            .map_err(|error| storage_error(&error))?;
        if norm_refs.is_some() {
            refresh_thread_references(tx, &message.id.to_string())?;
        }
        if is_new_delivery && inserted > 0 {
            let inbox: bool = tx
                .query_row(
                    "SELECT COALESCE(special_use = 'inbox', 0) FROM folders WHERE id = ?1 AND account_id = ?2",
                    (
                        message.folder_id.to_string(),
                        message.account_id.to_string(),
                    ),
                    |row| row.get::<_, bool>(0),
                )
                .optional()
                .map_err(|error| storage_error(&error))?
                .unwrap_or(false);
            if inbox {
                tx.execute(
                    "INSERT OR IGNORE INTO notification_intents (commit_id, account_id, message_id, folder_id, sender, subject, action_json, status)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending')",
                    (uuid::Uuid::new_v4().to_string(), message.account_id.to_string(), message.id.to_string(), message.folder_id.to_string(), notification_sender(&message.from), notification_subject(&message.subject, 80), notification_action_json(message.account_id, message.folder_id, message.id)),
                ).map_err(|error| storage_error(&error))?;
            }
        }
        Ok(())
    }

    /// 更新已有草稿信封（主题、摘要、发件人、附件标记、线程键）。
    ///
    /// # Errors
    ///
    /// 当邮件不存在或写入失败时返回错误。
    pub fn update_draft_envelope(&self, message: &MessageEnvelope) -> AppResult<()> {
        let thread_id = thread_id_for_message(message);
        let changed = self
            .conn
            .execute(
                "
                UPDATE messages SET
                    folder_id = ?2,
                    from_display_name = ?3,
                    from_address = ?4,
                    subject = ?5,
                    snippet = ?6,
                    has_attachment = ?7,
                    thread_id = ?8,
                    thread_subject = ?10
                WHERE id = ?1 AND account_id = ?9
                ",
                (
                    message.id.to_string(),
                    message.folder_id.to_string(),
                    message.from.display_name.as_deref(),
                    &message.from.address,
                    &message.subject,
                    &message.snippet,
                    i64::from(message.has_attachment),
                    thread_id.to_string(),
                    message.account_id.to_string(),
                    thread_subject_key(&message.subject),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(message_not_found(message.id));
        }
        Ok(())
    }

    /// 批量新增邮件信封元数据。
    ///
    /// # Errors
    ///
    /// 当任一邮件所属账户/文件夹不存在或写入失败时返回 `AppError::Storage`。
    pub fn insert_message_envelopes(&self, messages: &[MessageEnvelope]) -> AppResult<()> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        {
            let mut statement = tx
                .prepare(
                    "
                    INSERT INTO messages (
                        id, account_id, folder_id, from_display_name, from_address,
                        subject, snippet, seen, flagged, pinned, thread_id, has_attachment,
                        date_epoch, rfc_message_id, in_reply_to, references_ids, thread_subject
                    )
                    VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
                    ",
                )
                .map_err(|error| storage_error(&error))?;
            for message in messages {
                let (thread_id, norm_mid, norm_reply, norm_refs) =
                    crate::store::threads_inbox::resolve_and_merge_thread_in_tx(
                        &tx,
                        message.account_id,
                        &message.subject,
                        &message.from.address,
                        message.thread_id,
                        message.rfc_message_id.as_deref(),
                        message.in_reply_to.as_deref(),
                        None,
                    )?;
                statement
                    .execute(rusqlite::params![
                        message.id.to_string(),
                        message.account_id.to_string(),
                        message.folder_id.to_string(),
                        message.from.display_name.as_deref(),
                        &message.from.address,
                        &message.subject,
                        &message.snippet,
                        i64::from(message.seen),
                        i64::from(message.flagged),
                        i64::from(message.pinned),
                        thread_id.to_string(),
                        i64::from(message.has_attachment),
                        message.date_epoch,
                        norm_mid.as_deref(),
                        norm_reply.as_deref(),
                        norm_refs.as_deref(),
                        thread_subject_key(&message.subject),
                    ])
                    .map_err(|error| storage_error(&error))?;
                if norm_refs.is_some() {
                    refresh_thread_references(&tx, &message.id.to_string())?;
                }
            }
        }
        tx.commit().map_err(|error| storage_error(&error))
    }

    /// 持久化从完整 MIME 原文解析出的 `Message-ID` / `In-Reply-To` / `References` 并执行跨夹线程归并。
    ///
    /// # Errors
    ///
    /// 当邮件不存在或更新失败时返回错误。
    pub fn update_message_threading_headers(
        &self,
        message_id: mailbox_core::MessageId,
        rfc_message_id: Option<&str>,
        in_reply_to: Option<&str>,
        references_ids: Option<&str>,
    ) -> AppResult<mailbox_core::ThreadId> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        let thread_id = Self::update_message_threading_headers_in_tx(
            &tx,
            message_id,
            rfc_message_id,
            in_reply_to,
            references_ids,
        )?;
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(thread_id)
    }

    pub(super) fn update_message_threading_headers_in_tx(
        tx: &rusqlite::Transaction<'_>,
        message_id: mailbox_core::MessageId,
        rfc_message_id: Option<&str>,
        in_reply_to: Option<&str>,
        references_ids: Option<&str>,
    ) -> AppResult<mailbox_core::ThreadId> {
        let (account_id, subject, from_address,old_mid,old_reply,old_refs): (mailbox_core::AccountId, String, String,Option<String>,Option<String>,Option<String>) = tx
            .query_row(
                "SELECT account_id, subject, from_address,rfc_message_id,in_reply_to,references_ids FROM messages WHERE id = ?1",
                [message_id.to_string()],
                |row| Ok((parse_uuid_column(row, 0)?, row.get(1)?, row.get(2)?,row.get(3)?,row.get(4)?,row.get(5)?)),
            )
            .optional()
            .map_err(|error| storage_error(&error))?
            .ok_or_else(|| message_not_found(message_id))?;
        let (thread_id, norm_mid, norm_reply, norm_refs) =
            crate::store::threads_inbox::resolve_and_merge_thread_in_tx(
                tx,
                account_id,
                &subject,
                &from_address,
                None,
                rfc_message_id.or(old_mid.as_deref()),
                in_reply_to.or(old_reply.as_deref()),
                references_ids.or(old_refs.as_deref()),
            )?;
        tx.execute(
            "UPDATE messages
             SET rfc_message_id = COALESCE(?1, rfc_message_id),
                 in_reply_to = COALESCE(?2, in_reply_to),
                 references_ids = COALESCE(?3, references_ids),
                 thread_id = ?4
             WHERE id = ?5",
            (
                norm_mid.as_deref(),
                norm_reply.as_deref(),
                norm_refs.as_deref(),
                thread_id.to_string(),
                message_id.to_string(),
            ),
        )
        .map_err(|error| storage_error(&error))?;
        if norm_refs.is_some() {
            refresh_thread_references(tx, &message_id.to_string())?;
        }
        Ok(thread_id)
    }

    /// 显式设置某封邮件的本地会话线程。
    ///
    /// # Errors
    ///
    /// 当邮件不存在或写入失败时返回错误。
    pub fn set_message_thread(
        &self,
        message_id: mailbox_core::MessageId,
        thread_id: mailbox_core::ThreadId,
    ) -> AppResult<()> {
        let changed = self
            .conn
            .execute(
                "
                UPDATE messages
                SET thread_id = ?1
                WHERE id = ?2
                ",
                (thread_id.to_string(), message_id.to_string()),
            )
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(message_not_found(message_id));
        }
        Ok(())
    }

    /// 将邮件本地移动到目标文件夹。
    ///
    /// # Errors
    ///
    /// 当邮件或目标文件夹不存在、跨账户移动或写入失败时返回错误。
    pub fn move_message_to_folder(
        &self,
        message_id: mailbox_core::MessageId,
        target_folder_id: mailbox_core::FolderId,
    ) -> AppResult<()> {
        self.move_message_to_folder_with_outbox(message_id, target_folder_id, &[])
    }

    /// 复制邮件信封到目标文件夹，正文 blob 引用共享原邮件，全文索引同事务继承。
    ///
    /// # Errors
    ///
    /// 当邮件或目标文件夹不存在、跨账户复制或写入失败时返回错误。
    pub fn copy_message_to_folder(
        &self,
        source_message_id: mailbox_core::MessageId,
        new_message_id: mailbox_core::MessageId,
        target_folder_id: mailbox_core::FolderId,
    ) -> AppResult<()> {
        self.copy_message_to_folder_with_outbox(
            source_message_id,
            new_message_id,
            target_folder_id,
            &[],
        )
    }

    /// 收集单封邮件的 body/附件 blob 引用（含 EWS 伪 ref 等，调用方过滤）。
    ///
    /// # Errors
    ///
    /// 查询失败时返回错误。
    pub fn message_blob_refs(&self, message_id: mailbox_core::MessageId) -> AppResult<Vec<String>> {
        let mut refs = Vec::new();
        if let Some(body) = self.message_body_ref(message_id)?
            && !body.is_empty()
        {
            refs.push(body);
        }
        let mut statement = self
            .conn
            .prepare("SELECT blob_ref FROM attachments WHERE message_id = ?1")
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([message_id.to_string()], |row| row.get::<_, String>(0))
            .map_err(|error| storage_error(&error))?;
        for row in rows {
            let r = row.map_err(|error| storage_error(&error))?;
            if !r.is_empty() {
                refs.push(r);
            }
        }
        refs.sort();
        refs.dedup();
        Ok(refs)
    }

    /// 删除消息并清理全文索引；返回可删除的 blob 候选（调用方应 `filter_orphaned` 后再删文件）。
    ///
    /// 为方便调用，本方法在删除 **前** 收集 refs，删除 **后** 过滤出已无引用的列表。
    ///
    /// # Errors
    ///
    /// 当删除失败时返回 `AppError::Storage`。
    pub fn delete_message(&self, message_id: mailbox_core::MessageId) -> AppResult<()> {
        let _ = self.delete_message_collect_orphaned_blobs(message_id)?;
        Ok(())
    }

    /// 删除消息并返回应清理的 orphan blob refs。
    ///
    /// # Errors
    ///
    /// 删除或查询失败时返回错误。
    pub fn delete_message_collect_orphaned_blobs(
        &self,
        message_id: mailbox_core::MessageId,
    ) -> AppResult<Vec<String>> {
        self.delete_message_with_outbox(message_id, &[])
    }

    /// 单事务：删除消息 + outbox 意图同事务提交；返回应清理的 orphan blob refs。
    ///
    /// # Errors
    ///
    /// 删除、outbox 写入或 orphan 过滤失败时返回错误。
    pub fn delete_message_with_outbox(
        &self,
        message_id: mailbox_core::MessageId,
        operations: &[OutboxOperation],
    ) -> AppResult<Vec<String>> {
        let candidates = self.message_blob_refs(message_id)?;
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        tx.execute(
            "DELETE FROM search_message_rows WHERE message_id = ?1",
            [message_id.to_string()],
        )
        .map_err(|error| storage_error(&error))?;
        tx.execute(
            "DELETE FROM messages WHERE id = ?1",
            [message_id.to_string()],
        )
        .map_err(|error| storage_error(&error))?;
        for operation in operations {
            insert_outbox_operation_in_tx(&tx, operation)?;
        }
        tx.commit().map_err(|error| storage_error(&error))?;
        self.filter_orphaned_blob_refs(&candidates)
    }
}
