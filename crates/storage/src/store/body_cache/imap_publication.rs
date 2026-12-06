use crate::*;
use mailbox_core::ImapMessageUid;
use rusqlite::named_params;

// 以远端映射为准。本地乐观移动可先改变 messages.folder_id，而原 UID 仍有效。
const SAME_IMAP_MAPPING: &str = "messages.id=:message_id AND messages.account_id=:account_id
    AND EXISTS(SELECT 1 FROM imap_message_uids u
        WHERE u.message_id=messages.id AND u.account_id=messages.account_id
          AND u.folder_id=:folder_id AND u.uid_validity=:uid_validity AND u.uid=:uid)";

impl MailboxStore {
    /// 核对下载时的 IMAP UID 映射后，在同一事务中发布完整正文及缓存账目。
    ///
    /// # Errors
    ///
    /// SQL 或事务失败时返回错误。映射已经变化或丢失时返回 `false`。
    pub fn publish_imap_full_message_body(
        &self,
        expected: &ImapMessageUid,
        body_ref: &str,
        bytes: u64,
        accessed_at: i64,
    ) -> AppResult<bool> {
        let sql = format!(
            "UPDATE messages SET body_ref=:body_ref, body_partial=0 WHERE {SAME_IMAP_MAPPING}"
        );
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        let published = tx
            .execute(
                &sql,
                named_params! {
                    ":body_ref": body_ref,
                    ":message_id": expected.message_id.to_string(),
                    ":account_id": expected.account_id.to_string(),
                    ":folder_id": expected.folder_id.to_string(),
                    ":uid_validity": u64_to_i64(expected.uid_validity)?,
                    ":uid": expected.uid,
                },
            )
            .map_err(|error| storage_error(&error))?
            != 0;
        if published {
            self.touch_body_cache(expected.message_id, body_ref, bytes, accessed_at)?;
        }
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(published)
    }

    /// 仅在下载时的 IMAP UID 映射未变化且邮件仍缺完整正文时发布预取文件。
    ///
    /// # Errors
    ///
    /// SQL 更新失败时返回错误。映射变化、邮件已删或已有完整正文时返回 `false`。
    pub fn publish_imap_prefetched_message_body(
        &self,
        expected: &ImapMessageUid,
        body_ref: &str,
        partial: bool,
        has_attachment: bool,
        date_epoch: Option<i64>,
    ) -> AppResult<bool> {
        let sql = format!(
            "UPDATE messages
                SET body_ref=:body_ref, body_partial=:partial, has_attachment=:has_attachment,
                    date_epoch=COALESCE(date_epoch,:date_epoch)
              WHERE {SAME_IMAP_MAPPING} AND (body_ref IS NULL OR body_partial <> 0)"
        );
        self.conn
            .execute(
                &sql,
                named_params! {
                    ":body_ref": body_ref,
                    ":partial": partial,
                    ":has_attachment": has_attachment,
                    ":date_epoch": date_epoch,
                    ":message_id": expected.message_id.to_string(),
                    ":account_id": expected.account_id.to_string(),
                    ":folder_id": expected.folder_id.to_string(),
                    ":uid_validity": u64_to_i64(expected.uid_validity)?,
                    ":uid": expected.uid,
                },
            )
            .map(|changed| changed != 0)
            .map_err(|error| storage_error(&error))
    }
}
