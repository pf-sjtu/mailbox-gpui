use crate::*;
use std::{collections::HashSet, ops::RangeInclusive};

impl MailboxStore {
    /// 整体提交同文件夹已验证的 IMAP 对账及其游标。
    ///
    /// 完整对账的存在性以已验证的成员集合为准；增量仅删除明确报告的 UID。
    ///
    /// # Errors
    ///
    /// 文件夹坐标、本地游标变化或任意写入失败时整体回滚。
    pub fn commit_imap_verified_reconciliation(
        &self,
        account_id: mailbox_core::AccountId,
        expected: &ImapFolderState,
        state: &ImapFolderState,
        full: Option<(u32, &HashSet<u32>)>,
        vanished: &[RangeInclusive<u32>],
        flags: &[(u32, bool, bool)],
    ) -> AppResult<(usize, usize, Vec<String>)> {
        if expected.folder_id != state.folder_id
            || expected.uid_validity != state.uid_validity
            || expected.uid_next != state.uid_next
            || full.is_some() && !vanished.is_empty()
        {
            return Err(cursor_conflict());
        }
        let validity = optional_u64_to_i64(state.uid_validity)?
            .filter(|value| *value > 0)
            .ok_or_else(cursor_conflict)?;
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        if self
            .imap_folder_state(account_id, state.folder_id)?
            .as_ref()
            != Some(expected)
        {
            return Err(cursor_conflict());
        }
        let account = account_id.to_string();
        let folder = state.folder_id.to_string();
        let missing = reconciliation_deletions(&tx, &account, &folder, validity, full, vanished)?;
        let mut blob_refs = Vec::new();
        for message in &missing {
            blob_refs.extend(self.message_blob_refs(*message)?);
            let id = message.to_string();
            tx.execute("DELETE FROM search_message_rows WHERE message_id=?1", [&id])
                .map_err(|error| storage_error(&error))?;
            tx.execute("DELETE FROM messages WHERE id=?1", [&id])
                .map_err(|error| storage_error(&error))?;
        }
        let replayed = replay_reconciled_flags(&tx, &account, &folder, validity, flags)?;
        Self::write_imap_folder_state(&tx, account_id, state)?;
        let orphans = self.filter_orphaned_blob_refs(&blob_refs)?;
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok((missing.len(), replayed, orphans))
    }
}

fn reconciliation_deletions(
    tx: &Connection,
    account: &str,
    folder: &str,
    validity: i64,
    full: Option<(u32, &HashSet<u32>)>,
    vanished: &[RangeInclusive<u32>],
) -> AppResult<HashSet<mailbox_core::MessageId>> {
    let mut by_range = tx.prepare_cached(
        "SELECT u.uid,u.message_id FROM imap_message_uids u
         JOIN messages m ON m.id=u.message_id AND m.account_id=u.account_id AND m.folder_id=u.folder_id
         WHERE u.account_id=?1 AND u.folder_id=?2 AND u.uid_validity=?3 AND u.uid BETWEEN ?4 AND ?5",
    ).map_err(|error| storage_error(&error))?;
    let full_range = [1..=full.map_or(0, |(upper, _)| upper)];
    let ranges = if full.is_some() {
        full_range.as_slice()
    } else {
        vanished
    };
    let mut ids = HashSet::new();
    for range in ranges {
        if range.is_empty() || *range.start() == 0 {
            continue;
        }
        let rows = by_range
            .query_map(
                (
                    account,
                    folder,
                    validity,
                    i64::from(*range.start()),
                    i64::from(*range.end()),
                ),
                |row| Ok((row.get::<_, u32>(0)?, parse_uuid_column(row, 1)?)),
            )
            .map_err(|error| storage_error(&error))?;
        for row in rows {
            let (uid, id) = row.map_err(|error| storage_error(&error))?;
            if full.is_none_or(|(_, members)| !members.contains(&uid)) {
                ids.insert(id);
            }
        }
    }
    Ok(ids)
}

fn replay_reconciled_flags(
    tx: &Connection,
    account: &str,
    folder: &str,
    validity: i64,
    flags: &[(u32, bool, bool)],
) -> AppResult<usize> {
    let mut update = tx
        .prepare_cached(
            "UPDATE messages SET seen=?5,flagged=?6 WHERE account_id=?1 AND folder_id=?2 AND id=(
         SELECT message_id FROM imap_message_uids WHERE account_id=?1 AND folder_id=?2
            AND uid_validity=?3 AND uid=?4)",
        )
        .map_err(|error| storage_error(&error))?;
    flags.iter().try_fold(0, |count, &(uid, seen, flagged)| {
        update
            .execute((account, folder, validity, i64::from(uid), seen, flagged))
            .map(|updated| count + updated)
            .map_err(|error| storage_error(&error))
    })
}

fn cursor_conflict() -> AppError {
    AppError::Storage {
        code: "SYNC_CURSOR_CONFLICT".to_owned(),
        message: "local IMAP cursor or UID state changed before reconciliation".to_owned(),
        retryable: true,
    }
}
