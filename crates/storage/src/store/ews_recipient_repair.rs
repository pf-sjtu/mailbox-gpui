use super::search_fts;
use super::search_index::{format_sender_field, write_fts_row};
use crate::*;
use uuid::Uuid;

/// 一封已缓存但缺收件人索引的 Exchange 邮件。
#[derive(Debug)]
pub struct EwsRecipientRepairCandidate {
    /// 本地邮件标识。
    pub message_id: Uuid,
    /// 本轮读取时的远端身份。
    pub item_id: String,
    /// 本轮读取时的完整正文引用。
    pub body_ref: String,
}

/// 从持久游标之后取到的一批修复候选。
#[derive(Debug)]
pub struct EwsRecipientRepairBatch {
    account: Uuid,
    local_only: bool,
    cursor: String,
    /// 依本地主键排序的候选。
    pub messages: Vec<EwsRecipientRepairCandidate>,
}

fn progress_key(account: Uuid, local_only: bool) -> String {
    let scope = if local_only { "local" } else { "inbox" };
    format!("ews_recipient_v1/{scope}/{account}")
}

fn progress(conn: &rusqlite::Connection, key: &str) -> AppResult<(String, bool)> {
    conn.query_row(
        "SELECT cursor, completed FROM startup_repair_progress WHERE kind=?1",
        [key],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
    .map(Option::unwrap_or_default)
    .map_err(|error| storage_error(&error))
}

impl MailboxStore {
    /// 取下一批完整缓存。完成后仅检查持久标记，不再扫描邮件。
    ///
    /// # Errors
    ///
    /// 当存储查询失败时返回错误。
    pub fn next_ews_recipient_repair(
        &self,
        account: Uuid,
        limit: u32,
        local_only: bool,
    ) -> AppResult<Option<EwsRecipientRepairBatch>> {
        let (cursor, completed) = progress(&self.conn, &progress_key(account, local_only))?;
        if completed {
            return Ok(None);
        }
        let mut statement = self
            .conn
            .prepare_cached(
                "SELECT m.id, m.ews_item_id, m.body_ref FROM messages m
             WHERE m.account_id=?1 AND m.id>?2 AND m.ews_item_id IS NOT NULL
               AND m.body_partial=0 AND m.body_ref<>'' AND m.body_ref NOT LIKE 'ews-item:%'
               AND NOT EXISTS (
                   SELECT 1 FROM search_message_rows r
                   LEFT JOIN search_index_legacy i ON i.rowid=r.fts_rowid AND r.payload IS NULL
                   WHERE r.message_id=m.id AND (r.has_recipients OR length(i.recipients)>0)
               )
             ORDER BY m.id LIMIT ?3",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map((account.to_string(), &cursor, limit.clamp(1, 64)), |row| {
                Ok((row.get::<_, String>(0)?, row.get(1)?, row.get(2)?))
            })
            .map_err(|error| storage_error(&error))?;
        let mut messages = Vec::new();
        for row in rows {
            let (id, item_id, body_ref) = row.map_err(|error| storage_error(&error))?;
            let message_id = Uuid::parse_str(&id).map_err(|_| {
                AppError::validation("EWS_RECIPIENT_REPAIR_INVALID_ID", "邮件标识无效")
            })?;
            messages.push(EwsRecipientRepairCandidate {
                message_id,
                item_id,
                body_ref,
            });
        }
        Ok(Some(EwsRecipientRepairBatch {
            account,
            local_only,
            cursor,
            messages,
        }))
    }

    /// 逐封核对身份，仅填缺失的地址索引。远端暂时失败时可提交本地结果并保留游标。
    ///
    /// # Errors
    ///
    /// 当输入与批次不符或存储写入失败时返回错误，整批不会推进游标。
    pub fn commit_ews_recipient_repair(
        &self,
        batch: &EwsRecipientRepairBatch,
        recipients: &[String],
        mut advance: bool,
    ) -> AppResult<usize> {
        if batch.messages.len() != recipients.len() {
            return Err(AppError::validation(
                "EWS_RECIPIENT_REPAIR_MISMATCH",
                "收件人结果数量与批次不符",
            ));
        }
        let key = progress_key(batch.account, batch.local_only);
        let account = batch.account.to_string();
        let tx = rusqlite::Transaction::new_unchecked(
            &self.conn,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(|error| storage_error(&error))?;
        if progress(&tx, &key)? != (batch.cursor.clone(), false) {
            return Ok(0);
        }
        let mut updated = 0;
        for (message, recipients) in batch.messages.iter().zip(recipients) {
            let id = message.message_id.to_string();
            let live = tx.query_row(
                "SELECT m.ews_item_id, m.body_ref, m.subject, m.snippet, m.from_display_name, m.from_address
                 FROM messages m WHERE m.id=?1 AND m.account_id=?2 AND m.ews_item_id IS NOT NULL
                  AND m.body_partial=0 AND m.body_ref<>'' AND m.body_ref NOT LIKE 'ews-item:%'
                  AND NOT EXISTS (
                     SELECT 1 FROM search_message_rows r
                     LEFT JOIN search_index_legacy i ON i.rowid=r.fts_rowid AND r.payload IS NULL
                     WHERE r.message_id=m.id AND (r.has_recipients OR length(i.recipients)>0)
                  )",
                (&id, &account),
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?,
                           row.get::<_, String>(3)?, row.get::<_, Option<String>>(4)?, row.get::<_, String>(5)?)),
            ).optional().map_err(|error| storage_error(&error))?;
            let Some((live_item, live_body, subject, snippet, display, sender)) = live else {
                continue;
            };
            if live_item != message.item_id || live_body != message.body_ref {
                advance = false;
                continue;
            }
            let tokens = tokenize_search_list(recipients);
            if tokens.is_empty() {
                continue;
            }
            if let Some(mut row) = search_fts::read(&tx, &id)? {
                row.columns[3] = tokens;
                search_fts::update(&tx, &id, &row)?;
            } else {
                write_fts_row(
                    &tx,
                    &id,
                    &tokenize_search_text(&subject),
                    &tokenize_search_text(&snippet),
                    &tokenize_search_text(&format_sender_field(display.as_deref(), &sender)),
                    &tokens,
                    "",
                )?;
            }
            super::search_position_repair::clear_gaps(&tx, &id, false, true, false)?;
            updated += 1;
        }
        if advance {
            let cursor = batch.messages.last().map_or_else(
                || batch.cursor.clone(),
                |message| message.message_id.to_string(),
            );
            tx.execute(
                "INSERT INTO startup_repair_progress(kind,cursor,completed) VALUES (?1,?2,?3)
                 ON CONFLICT(kind) DO UPDATE SET cursor=excluded.cursor, completed=excluded.completed",
                (&key, &cursor, batch.messages.is_empty()),
            ).map_err(|error| storage_error(&error))?;
        }
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(updated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed(store: &MailboxStore, count: u128) -> Uuid {
        let account = Uuid::from_u128(1);
        store
            .conn
            .execute(
                "INSERT INTO accounts (id,email,display_name,protocol,auth_type,status)
             VALUES (?1,'fixture@example.test','Fixture','Exchange','Password','active')",
                [account.to_string()],
            )
            .unwrap();
        let folder = Uuid::from_u128(2).to_string();
        store
            .conn
            .execute(
                "INSERT INTO folders (id,account_id,name,path) VALUES (?1,?2,'Inbox','inbox')",
                (&folder, account.to_string()),
            )
            .unwrap();
        for n in 10..10 + count {
            let id = Uuid::from_u128(n);
            store.conn.execute(
                "INSERT INTO messages (id,account_id,folder_id,from_address,subject,snippet,body_ref,ews_item_id)
                 VALUES (?1,?2,?3,'sender@example.test','subject','snippet',?4,?5)",
                (id.to_string(),account.to_string(),&folder,format!("messages/{id}.eml"),n.to_string()),
            ).unwrap();
            store
                .index_message_content(id, "sender", "", "subject", "privateactualbody", "invoice")
                .unwrap();
        }
        account
    }

    fn indexed(store: &MailboxStore, id: Uuid) -> (String, String, String) {
        let row = search_fts::read(&store.conn, &id.to_string())
            .unwrap()
            .unwrap();
        let [_, body, _, recipients, attachments] = row.columns;
        (recipients, body, attachments)
    }

    #[test]
    fn preserves_index_and_retries_when_identity_changes() {
        let temp = tempfile::tempdir().unwrap();
        let db = temp.path().join("fixture.sqlite");
        let store = MailboxStore::open(&db).unwrap();
        let account = seed(&store, 3);
        let [a, b, c] = [10, 11, 12].map(Uuid::from_u128);
        let (_, body_before, attachments_before) = indexed(&store, a);
        let batch = store
            .next_ews_recipient_repair(account, 3, false)
            .unwrap()
            .unwrap();
        assert_eq!(batch.messages.len(), 3);
        store
            .upsert_search_document_full(account, b, "current", "", "")
            .unwrap();
        store.set_ews_item_id(c, "moved").unwrap();
        let values = ["cached", "obsolete", "wrong"].map(str::to_owned);
        assert_eq!(
            store
                .commit_ews_recipient_repair(&batch, &values, true)
                .unwrap(),
            1
        );
        assert_eq!(
            indexed(&store, a),
            (
                tokenize_search_list("cached"),
                body_before,
                attachments_before
            )
        );
        assert_eq!(indexed(&store, b).0, tokenize_search_list("current"));
        assert!(indexed(&store, c).0.is_empty());
        drop(store);

        let store = MailboxStore::open(&db).unwrap();
        let retry = store
            .next_ews_recipient_repair(account, 3, false)
            .unwrap()
            .unwrap();
        assert_eq!(retry.messages.len(), 1);
        assert_eq!(retry.messages[0].item_id, "moved");
        store
            .commit_ews_recipient_repair(&retry, &["recovered".into()], true)
            .unwrap();
        let done = store
            .next_ews_recipient_repair(account, 3, false)
            .unwrap()
            .unwrap();
        assert!(done.messages.is_empty());
        store.commit_ews_recipient_repair(&done, &[], true).unwrap();
        assert!(
            store
                .next_ews_recipient_repair(account, 3, false)
                .unwrap()
                .is_none()
        );
        assert_eq!(indexed(&store, c).0, tokenize_search_list("recovered"));
    }

    #[test]
    fn rolls_back_an_index_change_when_progress_cannot_be_written() {
        let store = MailboxStore::open(":memory:").unwrap();
        let account = seed(&store, 1);
        let batch = store
            .next_ews_recipient_repair(account, 16, false)
            .unwrap()
            .unwrap();
        store
            .conn
            .execute_batch(
                "CREATE TRIGGER fail_progress BEFORE INSERT ON startup_repair_progress
          BEGIN SELECT RAISE(ABORT,'fixture'); END;",
            )
            .unwrap();
        assert!(
            store
                .commit_ews_recipient_repair(&batch, &["cached".into()], true)
                .is_err()
        );
        assert!(indexed(&store, Uuid::from_u128(10)).0.is_empty());
        assert_eq!(
            store
                .next_ews_recipient_repair(account, 16, false)
                .unwrap()
                .unwrap()
                .messages
                .len(),
            1
        );
    }

    #[test]
    fn local_pass_does_not_skip_remote_candidates() {
        let store = MailboxStore::open(":memory:").unwrap();
        let account = seed(&store, 2);
        let batch = store
            .next_ews_recipient_repair(account, 16, true)
            .unwrap()
            .unwrap();
        store
            .commit_ews_recipient_repair(&batch, &["cached".into(), String::new()], true)
            .unwrap();
        let done = store
            .next_ews_recipient_repair(account, 16, true)
            .unwrap()
            .unwrap();
        store.commit_ews_recipient_repair(&done, &[], true).unwrap();
        let pending = store
            .next_ews_recipient_repair(account, 16, false)
            .unwrap()
            .unwrap();
        assert_eq!(pending.messages.len(), 1);
        assert_eq!(pending.messages[0].message_id, Uuid::from_u128(11));
    }
}
