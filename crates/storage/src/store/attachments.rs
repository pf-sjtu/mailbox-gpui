use crate::*;

impl MailboxStore {
    /// 批量读取列表项的首个有名称、非内嵌附件。
    ///
    /// # Errors
    ///
    /// 查询失败时返回存储错误。
    pub fn first_attachment_names(
        &self,
        ids: &[&str],
    ) -> AppResult<std::collections::HashMap<String, String>> {
        let mut names = std::collections::HashMap::new();
        for ids in ids.chunks(250) {
            let placeholders = vec!["?"; ids.len()].join(", ");
            let sql = format!(
                "SELECT m.id, (
                     SELECT a.filename FROM attachments a
                     WHERE a.message_id = m.id AND a.is_inline = 0
                         AND TRIM(a.filename) <> ''
                     ORDER BY a.rowid LIMIT 1
                 ) FROM messages m WHERE m.id IN ({placeholders})"
            );
            let mut statement = self
                .conn
                .prepare_cached(&sql)
                .map_err(|error| storage_error(&error))?;
            let rows = statement
                .query_map(rusqlite::params_from_iter(ids.iter()), |row| {
                    Ok((row.get(0)?, row.get::<_, Option<String>>(1)?))
                })
                .map_err(|error| storage_error(&error))?;
            for row in rows {
                let (id, name) = row.map_err(|error| storage_error(&error))?;
                if let Some(name) = name {
                    names.insert(id, name);
                }
            }
        }
        Ok(names)
    }

    /// 读取邮件附件元数据。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回 `AppError::Storage`。
    pub fn list_message_attachments(
        &self,
        message_id: mailbox_core::MessageId,
    ) -> AppResult<Vec<AttachmentMetadata>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT filename, mime_type, blob_ref
                FROM attachments
                WHERE message_id = ?1
                ORDER BY rowid
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([message_id.to_string()], |row| {
                Ok(AttachmentMetadata {
                    filename: row.get(0)?,
                    mime_type: row.get(1)?,
                    blob_ref: row.get(2)?,
                })
            })
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 新增附件元数据。
    ///
    /// # Errors
    ///
    /// 当邮件不存在或写入失败时返回 `AppError::Storage`。
    #[allow(clippy::too_many_arguments)]
    pub fn insert_attachment_metadata(
        &self,
        message_id: mailbox_core::MessageId,
        filename: &str,
        mime_type: &str,
        blob_ref: &str,
        is_inline: bool,
        content_id: Option<&str>,
        size: u64,
    ) -> AppResult<()> {
        self.conn
            .execute(
                "
                INSERT INTO attachments (
                    message_id, filename, mime_type, size, blob_ref, is_inline, content_id
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                ",
                (
                    message_id.to_string(),
                    filename,
                    mime_type,
                    i64::try_from(size).map_err(|_| {
                        AppError::validation(
                            "ATTACHMENT_TOO_LARGE",
                            "attachment size exceeds sqlite integer range",
                        )
                    })?,
                    blob_ref,
                    i64::from(is_inline),
                    content_id,
                ),
            )
            .map(|_| ())
            .map_err(|error| storage_error(&error))
    }

    /// 删除一封邮件的全部附件行（不删 messages 行）。调用方应先收集 blob 再 GC。
    ///
    /// # Errors
    ///
    /// 当删除失败时返回错误。
    pub fn delete_message_attachments(&self, message_id: mailbox_core::MessageId) -> AppResult<()> {
        self.conn
            .execute(
                "DELETE FROM attachments WHERE message_id = ?1",
                [message_id.to_string()],
            )
            .map(|_| ())
            .map_err(|error| storage_error(&error))
    }
}
