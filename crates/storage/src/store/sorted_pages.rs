use super::message_pages::{ENVELOPE_COLUMNS, SORT_EPOCH};
use crate::*;
use std::fmt::Write as _;

impl MailboxStore {
    /// 按列表头选择的顺序返回一页及每行的续页键。
    pub fn list_sorted_mail_page(
        &self,
        folders: Option<&[mailbox_core::FolderId]>,
        category: Option<&str>,
        now: i64,
        sort: SearchSort,
        bounds: (Option<SortedMailCursor>, Option<SortedMailCursor>),
        limit: u32,
    ) -> AppResult<Vec<(SortedMailCursor, MessageEnvelope)>> {
        let mut params: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
        let mut filter = format!(
            "({})",
            super::messages_read::build_category_snooze_filter(category, now, &mut params, 1)
        );
        if let Some(folders) = folders {
            let ids = folders.iter().map(ToString::to_string).collect::<Vec<_>>();
            let _ = write!(
                filter,
                " AND m.folder_id IN (SELECT value FROM json_each(?{}))",
                params.len() + 1
            );
            params.push(Box::new(
                serde_json::to_string(&ids).unwrap_or_else(|_| "[]".to_owned()),
            ));
        } else {
            filter
                .push_str(" AND m.folder_id IN (SELECT id FROM folders WHERE special_use='inbox')");
        }
        let text = sort.text_sql("m").unwrap_or_else(|| "''".to_owned());
        let date = if sort == SearchSort::CreatedAsc {
            SORT_EPOCH.to_owned()
        } else {
            format!("-({SORT_EPOCH})")
        };
        let key = format!("(-m.pinned, {text}, {date}, m.rowid)");
        for (cursor, cmp) in [(bounds.0, ">"), (bounds.1, "<=")] {
            if let Some(cursor) = cursor {
                if cursor.sort != sort {
                    return Err(mailbox_core::AppError::validation(
                        "LIST_CURSOR_INVALID",
                        "The list sort changed.",
                    ));
                }
                let i = params.len() + 1;
                let _ = write!(
                    filter,
                    " AND {key} {cmp} (?{i}, ?{}, ?{}, ?{})",
                    i + 1,
                    i + 2,
                    i + 3
                );
                params.push(Box::new(-i64::from(cursor.pinned)));
                params.push(Box::new(cursor.text));
                params.push(Box::new(if sort == SearchSort::CreatedAsc {
                    cursor.epoch
                } else {
                    cursor.epoch.saturating_neg()
                }));
                params.push(Box::new(cursor.rowid));
            }
        }
        let sql = format!(
            "SELECT {ENVELOPE_COLUMNS}, {text}, {SORT_EPOCH}, m.rowid FROM messages m
             WHERE {filter} ORDER BY -m.pinned, {text}, {date}, m.rowid LIMIT ?{}",
            params.len() + 1
        );
        params.push(Box::new(limit));
        let mut stmt = self
            .conn
            .prepare_cached(&sql)
            .map_err(|e| storage_error(&e))?;
        let mapped = stmt
            .query_map(
                rusqlite::params_from_iter(params.iter().map(AsRef::as_ref)),
                |row| {
                    let envelope = message_envelope_from_row(row)?;
                    let key = SortedMailCursor {
                        sort,
                        pinned: envelope.pinned,
                        text: row.get(12)?,
                        epoch: row.get(13)?,
                        rowid: row.get(14)?,
                    };
                    Ok((key, envelope))
                },
            )
            .map_err(|e| storage_error(&e))?;
        let (keys, mut envelopes): (Vec<_>, Vec<_>) = mapped
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| storage_error(&e))?
            .into_iter()
            .unzip();
        self.enrich_message_envelopes(&mut envelopes)?;
        Ok(keys.into_iter().zip(envelopes).collect())
    }
}
