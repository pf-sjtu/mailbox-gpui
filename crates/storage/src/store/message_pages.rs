use crate::*;

pub(super) const SORT_EPOCH: &str =
    "COALESCE(m.date_epoch, CAST(strftime('%s', m.created_at) AS INTEGER))";
pub(super) const ENVELOPE_COLUMNS: &str =
    "m.id, m.account_id, m.folder_id, m.from_display_name, m.from_address,
    m.subject, m.snippet, m.seen, m.flagged, m.pinned, m.has_attachment, m.date_epoch";

type PageRow = (MailListCursor, MessageEnvelope);

impl MailboxStore {
    /// 在只读快照中分页。统一收件箱首页直接取全局结果，其余查询按文件夹定位候选。
    /// `folder_ids` 为 `None` 时使用统一收件箱。
    pub fn list_mail_page(
        &self,
        folder_ids: Option<&[mailbox_core::FolderId]>,
        category: Option<&str>,
        now_epoch_secs: i64,
        after: Option<MailListCursor>,
        through: Option<MailListCursor>,
        limit: u32,
    ) -> AppResult<Vec<PageRow>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        let rows = if folder_ids.is_none() && after.is_none() && through.is_none() {
            unified_inbox_first_page(&tx, category, now_epoch_secs, limit)?
        } else {
            scoped_page(
                &tx,
                folder_ids,
                category,
                now_epoch_secs,
                after,
                through,
                limit,
            )?
        };
        let (keys, mut envelopes): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
        self.enrich_message_envelopes(&mut envelopes)?;
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(keys.into_iter().zip(envelopes).collect())
    }
}

fn unified_inbox_first_page(
    conn: &Connection,
    category: Option<&str>,
    now_epoch_secs: i64,
    limit: u32,
) -> AppResult<Vec<PageRow>> {
    let mut parameters = Vec::new();
    let filter = super::messages_read::build_category_snooze_filter(
        category,
        now_epoch_secs,
        &mut parameters,
        1,
    );
    let limit_idx = parameters.len() + 1;
    parameters.push(Box::new(limit));
    // 用行号和排序键选出最终页，再读取这批信封字段。
    let sql = format!(
        "WITH page AS MATERIALIZED (
             SELECT m.rowid AS message_rowid, m.pinned, {SORT_EPOCH} AS sort_epoch
             FROM messages m JOIN folders f ON f.id = m.folder_id
             WHERE f.special_use = 'inbox' AND m.pinned IN (0, 1) AND ({filter})
             ORDER BY m.pinned DESC, sort_epoch DESC, m.rowid DESC LIMIT ?{limit_idx}
         )
         SELECT {ENVELOPE_COLUMNS}, page.sort_epoch, page.message_rowid
         FROM page JOIN messages m ON m.rowid = page.message_rowid
         ORDER BY page.pinned DESC, page.sort_epoch DESC, page.message_rowid DESC"
    );
    let mut statement = conn
        .prepare_cached(&sql)
        .map_err(|error| storage_error(&error))?;
    let rows = statement
        .query_map(
            rusqlite::params_from_iter(parameters.iter().map(AsRef::as_ref)),
            page_row_from_row,
        )
        .map_err(|error| storage_error(&error))?;
    rows.collect::<Result<_, _>>()
        .map_err(|error| storage_error(&error))
}

fn scoped_page(
    conn: &Connection,
    folder_ids: Option<&[mailbox_core::FolderId]>,
    category: Option<&str>,
    now_epoch_secs: i64,
    after: Option<MailListCursor>,
    through: Option<MailListCursor>,
    limit: u32,
) -> AppResult<Vec<PageRow>> {
    let inbox_ids;
    let folder_ids = if let Some(ids) = folder_ids {
        ids
    } else {
        let mut stmt = conn
            .prepare_cached("SELECT id FROM folders WHERE special_use = 'inbox'")
            .map_err(|error| storage_error(&error))?;
        inbox_ids = stmt
            .query_map([], |row| parse_uuid_column(row, 0))
            .map_err(|error| storage_error(&error))?
            .collect::<Result<Vec<mailbox_core::FolderId>, _>>()
            .map_err(|error| storage_error(&error))?;
        &inbox_ids
    };
    let mut rows = Vec::new();
    // 先查置顶，再用普通邮件补余量。显式约束 pinned 让 SQLite 在每组中按日期索引 seek。
    for pinned in [true, false] {
        if after.is_some_and(|cursor| pinned && !cursor.0)
            || through.is_some_and(|cursor| !pinned && cursor.0)
        {
            continue;
        }
        let remaining = limit.saturating_sub(u32::try_from(rows.len()).unwrap_or(u32::MAX));
        if remaining == 0 {
            break;
        }
        let mut parameters: Vec<Box<dyn rusqlite::types::ToSql>> =
            vec![Box::new(String::new()), Box::new(i64::from(pinned))];
        let mut filter = format!(
            "({})",
            super::messages_read::build_category_snooze_filter(
                category,
                now_epoch_secs,
                &mut parameters,
                3,
            )
        );
        for (range, tie, (_, epoch, rowid)) in after
            .map(|cursor| ("<=", "<", cursor))
            .into_iter()
            .chain(through.map(|cursor| (">=", ">=", cursor)))
            .filter(|(_, _, cursor)| cursor.0 == pinned)
        {
            use std::fmt::Write as _;
            let epoch_idx = parameters.len() + 1;
            let rowid_idx = epoch_idx + 1;
            // 独立日期范围用于索引定位，元组过滤用于同秒的边界行。
            let _ = write!(
                filter,
                " AND {SORT_EPOCH} {range} ?{epoch_idx}
                      AND ({SORT_EPOCH}, m.rowid) {tie} (?{epoch_idx}, ?{rowid_idx})"
            );
            parameters.extend([
                Box::new(epoch) as Box<dyn rusqlite::types::ToSql>,
                Box::new(rowid),
            ]);
        }
        rows.extend(collect_folder_candidates(
            conn, folder_ids, remaining, parameters, &filter,
        )?);
    }
    Ok(rows)
}

fn collect_folder_candidates(
    conn: &Connection,
    folders: &[mailbox_core::FolderId],
    limit: u32,
    mut parameters: Vec<Box<dyn rusqlite::types::ToSql>>,
    filter: &str,
) -> AppResult<Vec<PageRow>> {
    let limit_idx = parameters.len() + 1;
    parameters.push(Box::new(limit));
    let sql = format!(
        "SELECT {ENVELOPE_COLUMNS}, {SORT_EPOCH} AS sort_epoch, m.rowid
         FROM messages m WHERE m.folder_id = ?1 AND m.pinned = ?2 AND {filter}
         ORDER BY sort_epoch DESC, m.rowid DESC LIMIT ?{limit_idx}"
    );
    let mut statement = conn
        .prepare_cached(&sql)
        .map_err(|error| storage_error(&error))?;
    let mut rows = Vec::new();
    for folder_id in folders {
        parameters[0] = Box::new(folder_id.to_string());
        let refs: Vec<&dyn rusqlite::types::ToSql> =
            parameters.iter().map(std::convert::AsRef::as_ref).collect();
        let local = statement
            .query_map(refs.as_slice(), page_row_from_row)
            .map_err(|error| storage_error(&error))?;
        for row in local {
            rows.push(row.map_err(|error| storage_error(&error))?);
        }
        rows.sort_unstable_by_key(|(key, _)| std::cmp::Reverse(*key));
        rows.truncate(limit as usize);
    }
    Ok(rows)
}

fn page_row_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<PageRow> {
    let envelope = message_envelope_from_row(row)?;
    Ok(((envelope.pinned, row.get(12)?, row.get(13)?), envelope))
}
