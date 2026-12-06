use crate::*;

impl MailboxStore {
    /// 读取已脱离当前 IMAP 映射的本地副本。
    ///
    /// # Errors
    ///
    /// 数据库读取或本地坐标解码失败时返回错误。
    pub fn imap_local_archive(
        &self,
        message_id: mailbox_core::MessageId,
    ) -> AppResult<Option<ImapLocalArchive>> {
        self.conn
            .query_row(
                "SELECT m.account_id, m.folder_id, f.path, f.uid_validity,
                        m.rfc_message_id, NULLIF(m.body_ref, ''), m.body_partial
                 FROM messages m
                 JOIN accounts a ON a.id=m.account_id AND a.protocol='ImapSmtp'
                 JOIN folders f ON f.id=m.folder_id AND f.account_id=m.account_id
                 WHERE m.id=?1 AND lower(COALESCE(f.special_use,''))<>'drafts'
                   AND NOT EXISTS (
                     SELECT 1 FROM imap_message_uids u
                     JOIN folders remote ON remote.id=u.folder_id
                        AND remote.account_id=u.account_id AND remote.uid_validity=u.uid_validity
                     WHERE u.message_id=m.id AND u.account_id=m.account_id
                       AND u.uid>0 AND u.uid_validity>0
                   )
                   AND NOT EXISTS (
                     SELECT 1 FROM outbox_operations o
                     WHERE o.account_id=m.account_id AND o.op_kind='append_draft'
                       AND o.status<>'done'
                       AND json_extract(CASE WHEN json_valid(o.payload_json)
                                             THEN o.payload_json END, '$.message_id')=m.id
                   )
                   AND NOT EXISTS (
                     SELECT 1 FROM scheduled_sends s
                     WHERE s.account_id=m.account_id AND s.draft_message_id=m.id
                       AND s.status IN ('pending', 'sending')
                   )
                   AND NOT EXISTS (
                     SELECT 1 FROM compose_send_attempts s
                     WHERE s.account_id=m.account_id AND s.id=m.id
                   )",
                [message_id.to_string()],
                |row| {
                    Ok((
                        parse_uuid_column(row, 0)?,
                        parse_uuid_column(row, 1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, Option<i64>>(3)?,
                        row.get::<_, Option<String>>(4)?,
                        row.get::<_, Option<String>>(5)?,
                        row.get::<_, bool>(6)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| storage_error(&error))?
            .map(
                |(
                    account_id,
                    folder_id,
                    folder_path,
                    validity,
                    rfc_message_id,
                    body_ref,
                    body_partial,
                )| {
                    Ok(ImapLocalArchive {
                        message_id,
                        account_id,
                        folder_id,
                        folder_path,
                        uid_validity: optional_i64_to_u64(validity)?,
                        rfc_message_id,
                        body_ref,
                        body_partial,
                    })
                },
            )
            .transpose()
    }

    /// 在同一读快照中核对归档身份并取得 UID 的本地归属及原始 Message-ID。
    ///
    /// # Errors
    ///
    /// 归档坐标已变化或没有可验证的 UIDVALIDITY 时返回 `IMAP_ARCHIVE_CHANGED`。
    pub fn imap_verified_copy_owner(
        &self,
        archive: &ImapLocalArchive,
        remote_uid: u32,
    ) -> AppResult<Option<(mailbox_core::MessageId, Option<String>)>> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        let current = self.imap_local_archive(archive.message_id)?;
        let unchanged = current.is_some_and(|current| {
            current.account_id == archive.account_id
                && current.folder_id == archive.folder_id
                && current.folder_path == archive.folder_path
                && current.uid_validity == archive.uid_validity
                && current.rfc_message_id == archive.rfc_message_id
        });
        let Some(validity) = archive.uid_validity.filter(|value| unchanged && *value > 0) else {
            return Err(archive_changed());
        };
        verified_copy_owner(&tx, archive, validity, remote_uid)
    }

    /// 将已验证的服务器信封保存为独立副本，原子提交 UID 和索引。
    ///
    /// # Errors
    /// 归档变化、坐标不匹配、UID 归属于不同身份或任一写入失败时返回错误。
    pub fn commit_imap_archive_copy(
        &self,
        archive: &ImapLocalArchive,
        copy: &ImapEnvelopeIngest,
    ) -> AppResult<mailbox_core::MessageId> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(|error| storage_error(&error))?;
        if self.imap_local_archive(archive.message_id)?.as_ref() != Some(archive) {
            return Err(archive_changed());
        }
        let mapping = &copy.mapping;
        let mut envelope = copy.envelope.clone();
        let Some(validity) = archive.uid_validity.filter(|value| *value > 0) else {
            return Err(archive_changed());
        };
        let Some(identity) = envelope
            .rfc_message_id
            .as_deref()
            .filter(|value| !value.is_empty())
        else {
            return Err(archive_changed());
        };
        if mapping.account_id != archive.account_id
            || mapping.folder_id != archive.folder_id
            || mapping.uid_validity != validity
            || mapping.uid == 0
            || envelope.id == archive.message_id
            || envelope.id != mapping.message_id
            || envelope.account_id != mapping.account_id
            || envelope.folder_id != mapping.folder_id
            || archive
                .rfc_message_id
                .as_deref()
                .is_some_and(|id| !same_archive_identity(id, identity))
        {
            return Err(archive_changed());
        }
        if let Some((owner, current_identity)) =
            verified_copy_owner(&tx, archive, validity, mapping.uid)?
        {
            if current_identity
                .as_deref()
                .is_some_and(|id| same_archive_identity(id, identity))
            {
                return Ok(owner);
            }
            return Err(AppError::validation(
                "IMAP_ARCHIVE_UID_OWNED",
                "服务端副本的 UID 已对应另一封本地邮件，请先同步文件夹",
            ));
        }
        envelope.thread_id = tx
            .query_row(
                "SELECT thread_id FROM messages WHERE id=?1",
                [archive.message_id.to_string()],
                |row| parse_optional_uuid_column(row, 0),
            )
            .map_err(|error| storage_error(&error))?;
        Self::insert_message_envelope_in_tx(&tx, &envelope, false)?;
        tx.execute(
            "INSERT INTO imap_message_uids (account_id, folder_id, message_id, uid_validity, uid, rfc822_size)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            (mapping.account_id.to_string(), mapping.folder_id.to_string(), mapping.message_id.to_string(),
                u64_to_i64(validity)?, mapping.uid, optional_u64_to_i64(copy.wire_size)?),
        ).map_err(|error| storage_error(&error))?;
        Self::index_message_document_in_tx(
            &tx,
            &SearchDocument {
                message_id: envelope.id,
                sender: &envelope.from.address,
                recipients: "",
                subject: &envelope.subject,
                body: &envelope.snippet,
                attachment_name: "",
            },
        )?;
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(envelope.id)
    }
}

fn archive_changed() -> AppError {
    AppError::validation(
        "IMAP_ARCHIVE_CHANGED",
        "本地归档或文件夹状态已变化，请重新打开邮件",
    )
}

fn same_archive_identity(stored: &str, verified: &str) -> bool {
    let stored = stored.trim();
    stored == verified
        || verified
            .strip_prefix('<')
            .and_then(|value| value.strip_suffix('>'))
            == Some(stored)
}

fn verified_copy_owner(
    tx: &rusqlite::Transaction<'_>,
    archive: &ImapLocalArchive,
    validity: u64,
    remote_uid: u32,
) -> AppResult<Option<(mailbox_core::MessageId, Option<String>)>> {
    tx.query_row(
        "SELECT u.message_id, m.rfc_message_id FROM imap_message_uids u
             JOIN messages m ON m.id=u.message_id AND m.account_id=u.account_id
             WHERE u.account_id=?1 AND u.folder_id=?2 AND u.uid_validity=?3 AND u.uid=?4
               AND u.uid>0",
        (
            archive.account_id.to_string(),
            archive.folder_id.to_string(),
            u64_to_i64(validity)?,
            remote_uid,
        ),
        |row| Ok((parse_uuid_column(row, 0)?, row.get(1)?)),
    )
    .optional()
    .map_err(|error| storage_error(&error))
}
