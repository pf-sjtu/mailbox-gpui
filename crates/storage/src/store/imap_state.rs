use crate::*;

pub(super) const UPSERT_IMAP_UID: &str = "
    INSERT INTO imap_message_uids (account_id, folder_id, message_id, uid_validity, uid, rfc822_size)
    VALUES (?1, ?2, ?3, ?4, ?5, ?6)
    ON CONFLICT(message_id) DO UPDATE SET
        account_id = excluded.account_id,
        folder_id = excluded.folder_id,
        uid_validity = excluded.uid_validity,
        uid = excluded.uid,
        rfc822_size = COALESCE(excluded.rfc822_size, CASE
            WHEN account_id = excluded.account_id AND folder_id = excluded.folder_id
             AND uid_validity = excluded.uid_validity AND uid = excluded.uid THEN rfc822_size END)";

impl MailboxStore {
    /// 串行核对当前 IMAP 坐标后执行已同步到磁盘的附件重命名。
    ///
    /// 回调只能执行快速的本地发布，不得下载、等待用户或调用其他数据库写入。
    ///
    /// # Errors
    /// 坐标变化、检查失败或文件发布失败时返回相应错误。
    pub fn publish_imap_attachment<T>(
        &self,
        expected: &ImapMessageUid,
        mailbox: &str,
        publish: impl FnOnce() -> AppResult<T>,
    ) -> AppResult<T> {
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(|error| storage_error(&error))?;
        let current: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM imap_message_uids u
                    JOIN messages m ON m.id=u.message_id AND m.account_id=u.account_id
                    JOIN folders f ON f.id=u.folder_id AND f.account_id=u.account_id
                        AND f.uid_validity=u.uid_validity
                    WHERE u.message_id=?1 AND u.account_id=?2 AND u.folder_id=?3
                      AND u.uid_validity=?4 AND u.uid=?5 AND f.path=?6)",
                (
                    expected.message_id.to_string(),
                    expected.account_id.to_string(),
                    expected.folder_id.to_string(),
                    u64_to_i64(expected.uid_validity)?,
                    expected.uid,
                    mailbox,
                ),
                |row| row.get(0),
            )
            .map_err(|error| storage_error(&error))?;
        if !current {
            return Err(AppError::validation(
                "ATTACHMENT_REMOTE_CHANGED",
                "邮件位置已变化，请先同步文件夹，再重新查看附件",
            ));
        }
        // 没有数据库变更。保持事务到重命名结束，避免另一连接先重绑 UID。
        let result = publish();
        drop(tx);
        result
    }

    /// 更新文件夹级 IMAP 游标字段，并 upsert `sync_states`。
    ///
    /// # Errors
    ///
    /// 当文件夹不存在、整数越界或写入失败时返回错误。
    pub fn upsert_imap_folder_state(
        &self,
        account_id: mailbox_core::AccountId,
        state: &ImapFolderState,
    ) -> AppResult<()> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        Self::write_imap_folder_state(&tx, account_id, state)?;
        tx.commit().map_err(|error| storage_error(&error))
    }

    pub(super) fn write_imap_folder_state(
        conn: &Connection,
        account_id: mailbox_core::AccountId,
        state: &ImapFolderState,
    ) -> AppResult<()> {
        let changed = conn
            .execute(
                "
                UPDATE folders
                SET uid_validity = ?1, uid_next = ?2, highest_modseq = ?3
                WHERE id = ?4 AND account_id = ?5
                ",
                (
                    optional_u64_to_i64(state.uid_validity)?,
                    optional_u64_to_i64(state.uid_next)?,
                    optional_u64_to_i64(state.highest_modseq)?,
                    state.folder_id.to_string(),
                    account_id.to_string(),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        if changed == 0 {
            return Err(folder_not_found(state.folder_id));
        }
        conn.execute(
            "
            INSERT INTO sync_states (
                account_id, folder_id, cursor_json, last_synced_at, error_json
            )
            VALUES (?1, ?2, ?3, CURRENT_TIMESTAMP, ?4)
            ON CONFLICT(account_id, folder_id) DO UPDATE SET
                cursor_json = excluded.cursor_json,
                last_synced_at = CURRENT_TIMESTAMP,
                error_json = excluded.error_json
            ",
            (
                account_id.to_string(),
                state.folder_id.to_string(),
                &state.cursor_json,
                state.error_json.as_deref(),
            ),
        )
        .map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 读取文件夹级 IMAP 游标字段。
    ///
    /// # Errors
    ///
    /// 当查询失败、字段越界或文件夹不存在时返回错误。
    pub fn imap_folder_state(
        &self,
        account_id: mailbox_core::AccountId,
        folder_id: mailbox_core::FolderId,
    ) -> AppResult<Option<ImapFolderState>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT
                    folders.uid_validity,
                    folders.uid_next,
                    folders.highest_modseq,
                    COALESCE(sync_states.cursor_json, '{}'),
                    sync_states.error_json
                FROM folders
                LEFT JOIN sync_states
                    ON sync_states.account_id = folders.account_id
                    AND sync_states.folder_id = folders.id
                WHERE folders.account_id = ?1 AND folders.id = ?2
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let mut rows = statement
            .query((account_id.to_string(), folder_id.to_string()))
            .map_err(|error| storage_error(&error))?;
        if let Some(row) = rows.next().map_err(|error| storage_error(&error))? {
            Ok(Some(ImapFolderState {
                folder_id,
                uid_validity: optional_i64_to_u64(
                    row.get(0).map_err(|error| storage_error(&error))?,
                )?,
                uid_next: optional_i64_to_u64(row.get(1).map_err(|error| storage_error(&error))?)?,
                highest_modseq: optional_i64_to_u64(
                    row.get(2).map_err(|error| storage_error(&error))?,
                )?,
                cursor_json: row.get(3).map_err(|error| storage_error(&error))?,
                error_json: row.get(4).map_err(|error| storage_error(&error))?,
            }))
        } else {
            Ok(None)
        }
    }

    /// 新增或更新本地消息与 IMAP UID 的映射。
    ///
    /// # Errors
    ///
    /// 当所属账户/文件夹/消息不存在、UID 越界或写入失败时返回错误。
    pub fn upsert_imap_message_uid(&self, mapping: &ImapMessageUid) -> AppResult<()> {
        self.conn
            .execute(
                UPSERT_IMAP_UID,
                (
                    mapping.account_id.to_string(),
                    mapping.folder_id.to_string(),
                    mapping.message_id.to_string(),
                    u64_to_i64(mapping.uid_validity)?,
                    i64::from(mapping.uid),
                    Option::<u32>::None,
                ),
            )
            .map(|_| ())
            .map_err(|error| storage_error(&error))
    }

    /// 读取当前文件夹版本下同一 UID 的服务端邮件大小。旧邮件可能没有该值。
    ///
    /// # Errors
    /// 查询失败或存储值超出范围时返回存储错误。
    pub fn imap_message_wire_size(
        &self,
        message_id: mailbox_core::MessageId,
    ) -> AppResult<Option<u64>> {
        self.imap_message_wire_metadata(message_id)
            .map(|metadata| metadata.and_then(|(_, size)| size))
    }

    /// 当前有效 IMAP 映射的账户与可选邮件大小；无当前映射返回 None。
    /// 乐观本地移动尚未写回时，仍以映射对应的服务端文件夹与 UIDVALIDITY 为准。
    ///
    /// # Errors
    /// 查询失败或存储值越界时返回错误。
    pub fn imap_message_wire_metadata(
        &self,
        message_id: mailbox_core::MessageId,
    ) -> AppResult<Option<(mailbox_core::AccountId, Option<u64>)>> {
        self.conn
            .query_row(
                "SELECT u.account_id,u.rfc822_size FROM imap_message_uids u
                  JOIN folders f ON f.id = u.folder_id AND f.account_id = u.account_id
                   AND f.uid_validity = u.uid_validity
                  JOIN messages m ON m.id=u.message_id AND m.account_id=u.account_id
                 WHERE u.message_id = ?1",
                [message_id.to_string()],
                |row| Ok((parse_uuid_column(row, 0)?, row.get::<_, Option<u64>>(1)?)),
            )
            .optional()
            .map_err(|error| storage_error(&error))
    }

    /// 只向仍与已验证远端坐标完全一致的当前映射写入邮件大小。
    ///
    /// # Errors
    /// 尺寸或 UIDVALIDITY 超出 `SQLite` 有符号整数范围、或写入失败时返回错误。
    pub fn record_verified_imap_wire_size(
        &self,
        expected: &ImapMessageUid,
        wire_size: u64,
    ) -> AppResult<bool> {
        let changed=self.conn.execute(
            "UPDATE imap_message_uids SET rfc822_size=?6
             WHERE account_id=?1 AND folder_id=?2 AND message_id=?3 AND uid_validity=?4 AND uid=?5
               AND EXISTS(SELECT 1 FROM messages m JOIN folders f ON f.id=?2 AND f.account_id=m.account_id
                 WHERE m.id=?3 AND m.account_id=?1 AND f.uid_validity=?4)",
            params![expected.account_id.to_string(),expected.folder_id.to_string(),expected.message_id.to_string(),
                u64_to_i64(expected.uid_validity)?,i64::from(expected.uid),u64_to_i64(wire_size)?],
        ).map_err(|e|storage_error(&e))?;
        Ok(changed > 0)
    }

    /// 根据 IMAP mailbox UID 反查本地消息 ID。
    ///
    /// # Errors
    ///
    /// 当查询失败或 UUID 非法时返回错误。
    pub fn message_id_by_imap_uid(
        &self,
        account_id: mailbox_core::AccountId,
        folder_id: mailbox_core::FolderId,
        uid_validity: u64,
        uid: u32,
    ) -> AppResult<Option<mailbox_core::MessageId>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT message_id
                FROM imap_message_uids
                WHERE account_id = ?1
                    AND folder_id = ?2
                    AND uid_validity = ?3
                    AND uid = ?4
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let mut rows = statement
            .query((
                account_id.to_string(),
                folder_id.to_string(),
                u64_to_i64(uid_validity)?,
                i64::from(uid),
            ))
            .map_err(|error| storage_error(&error))?;
        if let Some(row) = rows.next().map_err(|error| storage_error(&error))? {
            Ok(Some(
                parse_uuid_column(row, 0).map_err(|error| storage_error(&error))?,
            ))
        } else {
            Ok(None)
        }
    }

    /// 根据本地消息 ID 查询 IMAP UID 映射。
    ///
    /// # Errors
    ///
    /// 当查询失败、字段越界或 UUID 非法时返回错误。
    pub fn imap_uid_by_message_id(
        &self,
        message_id: mailbox_core::MessageId,
    ) -> AppResult<Option<ImapMessageUid>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT account_id, folder_id, message_id, uid_validity, uid
                FROM imap_message_uids
                WHERE message_id = ?1
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let mut rows = statement
            .query([message_id.to_string()])
            .map_err(|error| storage_error(&error))?;
        if let Some(row) = rows.next().map_err(|error| storage_error(&error))? {
            imap_message_uid_from_row(row)
                .map(Some)
                .map_err(|error| storage_error(&error))
        } else {
            Ok(None)
        }
    }

    /// 删除单封本地消息的 IMAP UID 映射。
    ///
    /// # Errors
    ///
    /// 当删除失败时返回错误。消息没有映射时视为成功。
    pub fn delete_imap_message_uid(&self, message_id: mailbox_core::MessageId) -> AppResult<()> {
        self.conn
            .execute(
                "DELETE FROM imap_message_uids WHERE message_id = ?1",
                [message_id.to_string()],
            )
            .map(|_| ())
            .map_err(|error| storage_error(&error))
    }

    /// 列出某 IMAP 文件夹在指定 UIDVALIDITY 下的全部本地 UID 映射。
    ///
    /// # Errors
    ///
    /// 当查询失败、字段越界或 UUID 非法时返回错误。
    pub fn imap_uids_by_folder(
        &self,
        account_id: mailbox_core::AccountId,
        folder_id: mailbox_core::FolderId,
        uid_validity: u64,
    ) -> AppResult<Vec<ImapMessageUid>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT account_id, folder_id, message_id, uid_validity, uid
                FROM imap_message_uids
                WHERE account_id = ?1
                    AND folder_id = ?2
                    AND uid_validity = ?3
                ORDER BY uid
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map(
                (
                    account_id.to_string(),
                    folder_id.to_string(),
                    u64_to_i64(uid_validity)?,
                ),
                imap_message_uid_from_row,
            )
            .map_err(|error| storage_error(&error))?;

        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 仅读取对账需要的 UID，避免为每封邮件解码和分配无关的映射字段。
    ///
    /// # Errors
    ///
    /// 查询失败或 UID 越界时返回存储错误。
    pub fn imap_reconcile_uids(
        &self,
        account_id: mailbox_core::AccountId,
        folder_id: mailbox_core::FolderId,
        uid_validity: u64,
    ) -> AppResult<Vec<u32>> {
        let mut statement = self
            .conn
            .prepare_cached(
                "SELECT uid FROM imap_message_uids
             WHERE account_id=?1 AND folder_id=?2 AND uid_validity=?3 ORDER BY uid",
            )
            .map_err(|error| storage_error(&error))?;
        statement
            .query_map(
                (
                    account_id.to_string(),
                    folder_id.to_string(),
                    u64_to_i64(uid_validity)?,
                ),
                |row| row.get(0),
            )
            .map_err(|error| storage_error(&error))?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 批量返回指定 UID 集合中已存在本地映射的 UID（同步批内查重）。
    ///
    /// # Errors
    ///
    /// 当查询失败或字段越界时返回错误。
    pub fn imap_existing_uids(
        &self,
        account_id: mailbox_core::AccountId,
        folder_id: mailbox_core::FolderId,
        uid_validity: u64,
        uids: &[u32],
    ) -> AppResult<std::collections::HashSet<u32>> {
        if uids.is_empty() {
            return Ok(std::collections::HashSet::new());
        }
        let placeholders = uids
            .iter()
            .enumerate()
            .map(|(index, _)| format!("?{}", index + 4))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "
            SELECT uid
            FROM imap_message_uids
            WHERE account_id = ?1
                AND folder_id = ?2
                AND uid_validity = ?3
                AND uid IN ({placeholders})
            "
        );
        let mut statement = self
            .conn
            .prepare(&sql)
            .map_err(|error| storage_error(&error))?;
        let mut params: Vec<Box<dyn rusqlite::types::ToSql>> = vec![
            Box::new(account_id.to_string()),
            Box::new(folder_id.to_string()),
            Box::new(u64_to_i64(uid_validity)?),
        ];
        params.extend(uids.iter().map(|uid| Box::new(i64::from(*uid)) as _));
        let param_refs: Vec<&dyn rusqlite::types::ToSql> =
            params.iter().map(std::convert::AsRef::as_ref).collect();
        let rows = statement
            .query_map(param_refs.as_slice(), |row| row.get::<_, u32>(0))
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<std::collections::HashSet<_>, _>>()
            .map_err(|error| storage_error(&error))
    }
}
