//! 只读搜索发现的损坏行，由同一数据库服务的写连接重建。
use super::{search_fts, search_index::format_sender_field};
use crate::{AppResult, CachedSearchPositions, MailboxStore, SearchDocument, storage_error};
use crate::{tokenize_search_list, tokenize_search_text, truncate_index_body};
use mailbox_core::MessageId;
use rusqlite::{OptionalExtension as _, Transaction, TransactionBehavior};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

const MAX_QUEUED: usize = 1024;

#[derive(Clone, Default)]
pub(crate) struct SearchDamageQueue(Arc<Mutex<VecDeque<MessageId>>>);

impl SearchDamageQueue {
    pub(super) fn schedule(&self, id: MessageId) {
        let mut pending = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if pending.len() < MAX_QUEUED && !pending.contains(&id) {
            pending.push_back(id);
            eprintln!("[search] SEARCH_INDEX_PAYLOAD_DAMAGED: queued local index repair");
        }
    }

    fn complete(&self, id: MessageId) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|pending| *pending != id);
    }

    fn take_turn(&self, limit: usize) -> Vec<MessageId> {
        let mut pending = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let ids: Vec<_> = pending.iter().copied().take(limit).collect();
        // 本轮未完成的候选仍留队，下一轮先处理后续候选。
        pending.rotate_left(ids.len());
        ids
    }

    pub(crate) fn has_pending(&self) -> bool {
        !self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty()
    }
}

/// 可用于重新构建损坏索引行的本地邮件及正文引用。
pub struct DamagedSearchDocument {
    /// 邮件 ID。
    pub id: MessageId,
    /// 当前可供本地恢复的完整正文 blob 引用。
    pub body_ref: Option<String>,
}

impl MailboxStore {
    /// 读取一小批曾因载荷损坏而降级的候选。读不出正文时仍可修复展示载荷。
    ///
    /// # Errors
    ///
    /// 查询当前正文引用失败时返回存储错误。
    pub fn damaged_search_documents(&self, limit: usize) -> AppResult<Vec<DamagedSearchDocument>> {
        self.search_damage
            .take_turn(limit)
            .into_iter()
            .map(|id| {
                Ok(DamagedSearchDocument {
                    id,
                    body_ref: current_body_ref(&self.conn, id)?,
                })
            })
            .collect()
    }

    /// 复核载荷仍损坏且正文引用未变化，然后从当前信封和可用本地 MIME 修复。
    ///
    /// # Errors
    ///
    /// 事务读写失败时返回存储错误，候选保留在队列中。
    pub fn repair_damaged_search_document(
        &self,
        candidate: &DamagedSearchDocument,
        cached: &CachedSearchPositions,
    ) -> AppResult<()> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(|error| storage_error(&error))?;
        if current_body_ref(&tx, candidate.id)? != candidate.body_ref {
            return Ok(());
        }
        let rowid = damaged_rowid(&tx, candidate.id)?;
        if let Some(rowid) = rowid {
            rebuild(&tx, candidate.id, rowid, cached)?;
        }
        tx.commit().map_err(|error| storage_error(&error))?;
        self.search_damage.complete(candidate.id);
        Ok(())
    }
}

fn current_body_ref(conn: &rusqlite::Connection, id: MessageId) -> AppResult<Option<String>> {
    conn.query_row(
        "SELECT CASE WHEN body_partial=0 AND body_ref NOT LIKE 'ews-item:%' THEN nullif(body_ref,'') END
         FROM messages WHERE id=?1", [id.to_string()], |row| row.get(0),
    ).optional().map(Option::flatten).map_err(|error| storage_error(&error))
}

fn damaged_rowid(tx: &Transaction<'_>, id: MessageId) -> AppResult<Option<i64>> {
    let mut decode = search_fts::IndexDecoder::default();
    tx.query_row(
        "SELECT fts_rowid,payload,NULL,NULL,NULL,NULL,NULL FROM search_message_rows
         WHERE message_id=?1 AND payload IS NOT NULL",
        [id.to_string()],
        |row| match decode.columns(row, 1) {
            Ok(_) => Ok(None),
            Err(error) if search_fts::is_payload_error(&error) => row.get(0).map(Some),
            Err(error) => Err(error),
        },
    )
    .optional()
    .map(Option::flatten)
    .map_err(|error| storage_error(&error))
}

fn rebuild(
    tx: &Transaction<'_>,
    id: MessageId,
    rowid: i64,
    cached: &CachedSearchPositions,
) -> AppResult<()> {
    let (subject, snippet, display, address): (String, String, Option<String>, String) = tx
        .query_row(
            "SELECT subject,snippet,from_display_name,from_address FROM messages WHERE id=?1",
            [id.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .map_err(|error| storage_error(&error))?;
    let sender = format_sender_field(display.as_deref(), &address);
    if let (Some(body), Some(recipients), Some(attachment_name)) = (
        cached.body.as_deref(),
        cached.recipients.as_deref(),
        cached.attachment_names.as_deref(),
    ) {
        return MailboxStore::index_message_document_in_tx(
            tx,
            &SearchDocument {
                message_id: id,
                subject: &subject,
                sender: &sender,
                body: truncate_index_body(body),
                recipients,
                attachment_name,
            },
        );
    }
    // 缺少完整原件时保留 contentless FTS 的既有词位和收件人标志，
    // 仅用可信来源重建显示载荷，等待正常同步补全全部字段。
    search_fts::replace_damaged_payload(
        tx,
        rowid,
        [
            &tokenize_search_text(&subject),
            &tokenize_search_text(truncate_index_body(
                cached.body.as_deref().unwrap_or(&snippet),
            )),
            &tokenize_search_text(&sender),
            &tokenize_search_list(cached.recipients.as_deref().unwrap_or_default()),
            &tokenize_search_list(cached.attachment_names.as_deref().unwrap_or_default()),
        ],
    )
}
