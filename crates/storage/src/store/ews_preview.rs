use super::{search_fts, search_index::format_sender_field};
use crate::{
    AppResult, MailboxStore, OptionalExtension as _, SearchDocument, storage_error,
    tokenize_search_text,
};
use uuid::Uuid;

impl MailboxStore {
    /// 当预览为空且 `ItemId` 仍有效时，同时补写 EWS 信封和可搜索预览。
    ///
    /// # Errors
    ///
    /// 存储或索引写入失败时返回存储错误。
    pub fn backfill_ews_preview(
        &self,
        account_id: Uuid,
        message_id: Uuid,
        item_id: &str,
        preview: &str,
    ) -> AppResult<bool> {
        if preview.trim().is_empty() {
            return Ok(false);
        }
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        let id = message_id.to_string();
        let existing = tx
            .query_row(
                "SELECT snippet, subject, from_display_name, from_address FROM messages
             WHERE id=?1 AND account_id=?2 AND ews_item_id=?3",
                (&id, account_id.to_string(), item_id),
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| storage_error(&error))?;
        let Some((snippet, subject, from_name, from_address)) = existing else {
            return Ok(false);
        };
        if !snippet.trim().is_empty() && !mailbox_core::preview::damaged_preview(&snippet) {
            return Ok(false);
        }
        tx.execute("UPDATE messages SET snippet=?2 WHERE id=?1", (&id, preview))
            .map_err(|error| storage_error(&error))?;
        if let Some(mut row) = search_fts::read(&tx, &id)? {
            if row.columns[1].trim().is_empty() || row.columns[1] == tokenize_search_text(&snippet)
            {
                row.columns[1] = tokenize_search_text(preview);
                search_fts::update(&tx, &id, &row)?;
            }
        } else {
            let sender = format_sender_field(from_name.as_deref(), &from_address);
            Self::index_message_document_in_tx(
                &tx,
                &SearchDocument {
                    message_id,
                    sender: &sender,
                    recipients: "",
                    subject: &subject,
                    body: preview,
                    attachment_name: "",
                },
            )?;
        }
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(true)
    }
}
