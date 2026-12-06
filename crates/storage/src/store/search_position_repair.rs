use super::{
    search_fts,
    search_index::{format_sender_field, truncate_index_body},
};
use crate::*;
use rusqlite::{Connection, Transaction, TransactionBehavior};

pub(super) const KIND: &str = "search_positions_v2";
const BODY: u8 = 1;
const RECIPIENTS: u8 = 2;
const ATTACHMENTS: u8 = 4;

/// 本地 MIME 中可恢复的原文。缺少来源时使用 None。
#[derive(Default)]
pub struct CachedSearchPositions {
    /// 已缓存的正文纯文本或同一索引口径的正文前缀。
    pub body: Option<String>,
    /// 完整的收件人地址和显示名。
    pub recipients: Option<String>,
    /// 完整的附件名。
    pub attachment_names: Option<String>,
}

/// 一批待补位置的邮件及其读取时的正文引用。
pub struct SearchPositionRepairBatch {
    cursor: String,
    /// 按主键递增的 (邮件 ID, 可用的完整正文引用)。
    pub messages: Vec<(String, Option<String>)>,
}

fn progress(conn: &Connection) -> AppResult<Option<String>> {
    conn.query_row(
        "SELECT cursor FROM startup_repair_progress WHERE kind=?1 AND completed=0",
        [KIND],
        |row| row.get(0),
    )
    .optional()
    .map_err(|error| storage_error(&error))
}

pub(super) fn schedule_existing_positions(conn: &Connection) -> AppResult<()> {
    conn.execute(
        "DELETE FROM startup_repair_progress WHERE kind='search_positions_v1'",
        [],
    )
    .map_err(|error| storage_error(&error))?;
    conn.execute(
        "INSERT OR IGNORE INTO startup_repair_progress(kind,cursor,completed)
         SELECT ?1,'',0 WHERE EXISTS(SELECT 1 FROM search_message_rows)",
        [KIND],
    )
    .map(|_| ())
    .map_err(|error| storage_error(&error))
}

impl MailboxStore {
    /// 存量短语结果可能漏项或误留排除项时，提供结果页可读的提示状态。
    ///
    /// # Errors
    ///
    /// 读取修复进度失败时返回存储错误。
    pub fn search_positions_incomplete(&self) -> AppResult<bool> {
        self.conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM startup_repair_progress
                              WHERE kind IN (?1,'search_positions_v1') AND completed=0)
                     OR EXISTS(SELECT 1 FROM search_position_gaps)",
                [KIND],
                |row| row.get(0),
            )
            .map_err(|error| storage_error(&error))
    }

    /// 取持久游标之后的一批旧邮件，无待续跑任务时返回 None。
    ///
    /// # Errors
    ///
    /// 查询失败时返回存储错误。
    pub fn next_search_position_batch(
        &self,
        limit: u32,
    ) -> AppResult<Option<SearchPositionRepairBatch>> {
        let Some(cursor) = progress(&self.conn)? else {
            return Ok(None);
        };
        let mut statement = self
            .conn
            .prepare_cached(
                "SELECT m.id, CASE WHEN m.body_partial=0 AND m.body_ref<>'' THEN m.body_ref END
             FROM messages m WHERE m.id>?1
               AND EXISTS(SELECT 1 FROM search_message_rows r WHERE r.message_id=m.id AND r.payload IS NULL)
             ORDER BY m.id LIMIT ?2",
            )
            .map_err(|error| storage_error(&error))?;
        let messages = statement
            .query_map((&cursor, limit.clamp(1, 64)), |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .map_err(|error| storage_error(&error))?
            .collect::<rusqlite::Result<_>>()
            .map_err(|error| storage_error(&error))?;
        Ok(Some(SearchPositionRepairBatch { cursor, messages }))
    }

    /// 同事务补齐位置、保存剩余覆盖缺口与推进游标。
    ///
    /// # Errors
    ///
    /// 批次和缓存读取结果不匹配，或写入失败时返回错误。
    pub fn commit_search_position_batch(
        &self,
        batch: &SearchPositionRepairBatch,
        cached: &[CachedSearchPositions],
    ) -> AppResult<usize> {
        if batch.messages.len() != cached.len() {
            return Err(AppError::validation(
                "SEARCH_POSITION_REPAIR_MISMATCH",
                "索引修复结果与批次长度不同",
            ));
        }
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(|error| storage_error(&error))?;
        if progress(&tx)?.as_deref() != Some(&batch.cursor) {
            return Ok(0);
        }
        let mut cursor = batch.cursor.as_str();
        let mut processed = 0;
        for ((id, body_ref), cached) in batch.messages.iter().zip(cached) {
            let ref_now = tx
                .query_row(
                    "SELECT CASE WHEN body_partial=0 AND body_ref<>'' THEN body_ref END
                     FROM messages WHERE id=?1",
                    [id],
                    |row| row.get::<_, Option<String>>(0),
                )
                .optional()
                .map_err(|error| storage_error(&error))?;
            if let Some(ref_now) = ref_now {
                if &ref_now != body_ref {
                    break;
                }
                repair_message_positions(&tx, id, cached)?;
            }
            cursor = id;
            processed += 1;
        }
        // 离线导入可在修复期间加入主键小于游标的兼容行。到尾时从头续扫。
        let complete = batch.messages.is_empty() && !legacy_rows_pending(&tx)?;
        if complete {
            search_fts::finish_migration(&tx)?;
        }
        tx.execute(
            "UPDATE startup_repair_progress SET cursor=?2,completed=?3 WHERE kind=?1",
            (
                KIND,
                if batch.messages.is_empty() {
                    ""
                } else {
                    cursor
                },
                complete,
            ),
        )
        .map_err(|error| storage_error(&error))?;
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(processed)
    }
}

fn legacy_rows_pending(conn: &Connection) -> AppResult<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM search_index_legacy_docsize i
                       JOIN search_message_rows r ON r.fts_rowid=i.id AND r.payload IS NULL
                       JOIN messages m ON m.id=r.message_id)",
        [],
        |row| row.get(0),
    )
    .map_err(|error| storage_error(&error))
}

fn read_gaps(conn: &Connection, id: &str) -> AppResult<u8> {
    conn.query_row(
        "SELECT unresolved FROM search_position_gaps WHERE message_id=?1",
        [id],
        |row| row.get(0),
    )
    .optional()
    .map(Option::unwrap_or_default)
    .map_err(|error| storage_error(&error))
}

fn write_gaps(conn: &Connection, id: &str, unresolved: u8) -> AppResult<()> {
    if unresolved == 0 {
        conn.execute("DELETE FROM search_position_gaps WHERE message_id=?1", [id])
    } else {
        conn.execute(
            "INSERT INTO search_position_gaps(message_id,unresolved) VALUES (?1,?2)
             ON CONFLICT(message_id) DO UPDATE SET unresolved=excluded.unresolved",
            (id, unresolved),
        )
    }
    .map(|_| ())
    .map_err(|error| storage_error(&error))
}

pub(super) fn clear_gaps(
    conn: &Connection,
    id: &str,
    body: bool,
    recipients: bool,
    attachments: bool,
) -> AppResult<()> {
    let mask = (u8::from(body) * BODY)
        | (u8::from(recipients) * RECIPIENTS)
        | (u8::from(attachments) * ATTACHMENTS);
    if mask != 0 {
        let previous = read_gaps(conn, id)?;
        if previous & mask != 0 {
            write_gaps(conn, id, previous & !mask)?;
        }
    }
    Ok(())
}

pub(super) fn repair_copied_positions(
    tx: &Transaction<'_>,
    source: &str,
    id: &str,
) -> AppResult<()> {
    let inherited = read_gaps(tx, source)?;
    if inherited != 0 {
        write_gaps(tx, id, inherited)?;
    }
    repair_message_positions(tx, id, &CachedSearchPositions::default())?;
    Ok(())
}

fn repair_message_positions(
    tx: &Transaction<'_>,
    id: &str,
    cached: &CachedSearchPositions,
) -> AppResult<()> {
    let Some(mut row) = search_fts::read(tx, id)?.filter(|row| row.legacy) else {
        return Ok(());
    };
    let (subject, snippet, display, sender) = tx
        .query_row(
            "SELECT subject, snippet, from_display_name, from_address FROM messages WHERE id=?1",
            [id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, String>(3)?,
                ))
            },
        )
        .map_err(|error| storage_error(&error))?;
    let db_attachments: Option<String> = if cached.attachment_names.is_none()
        && !row.columns[4].is_empty()
        && !has_search_list_positions(&row.columns[4])
    {
        tx.query_row(
            "SELECT group_concat(replace(filename,char(30),' '),char(30)) FROM
             (SELECT filename FROM attachments WHERE message_id=?1 ORDER BY id)",
            [id],
            |row| row.get(0),
        )
        .map_err(|error| storage_error(&error))?
    } else {
        None
    };
    let old_gaps = read_gaps(tx, id)?;
    let sender = format_sender_field(display.as_deref(), &sender);
    let fields = [
        (Some(subject.as_str()), None, 0),
        (
            cached.body.as_deref().map(truncate_index_body),
            Some(snippet.as_str()),
            BODY,
        ),
        (Some(sender.as_str()), None, 0),
        (cached.recipients.as_deref(), None, RECIPIENTS),
        (
            cached
                .attachment_names
                .as_deref()
                .or(db_attachments.as_deref()),
            None,
            ATTACHMENTS,
        ),
    ];
    let mut unresolved = old_gaps;
    for (column, (raw, fallback, gap)) in row.columns.iter_mut().zip(fields) {
        let is_list = matches!(gap, RECIPIENTS | ATTACHMENTS);
        let has_positions = if is_list {
            has_search_list_positions(column)
        } else {
            has_search_positions(column)
        };
        if has_positions && !(old_gaps & gap != 0 && raw.is_some()) {
            continue;
        }
        if raw.is_none() && !column.is_empty() {
            unresolved |= gap;
        }
        if raw.is_some() {
            unresolved &= !gap;
        }
        if is_list {
            replace_search_list_positions(column, raw);
        } else if let Some(text) = raw.or(fallback) {
            replace_search_positions(column, text);
        }
    }
    search_fts::move_legacy(tx, id, &row)?;
    if unresolved != old_gaps {
        write_gaps(tx, id, unresolved)?;
    }
    Ok(())
}
