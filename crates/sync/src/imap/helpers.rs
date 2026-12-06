use super::*;

pub(crate) const ROUTINE_SEARCH_UID_LIMIT: usize = 400;

pub(crate) fn search_since_max_uids(
    history_backfill: bool,
    is_first_pass: bool,
    large_catch_up: bool,
) -> Option<usize> {
    if history_backfill || is_first_pass || large_catch_up {
        None
    } else {
        Some(ROUTINE_SEARCH_UID_LIMIT)
    }
}

pub(crate) fn cursor_uid_next(
    advance_forward_cursor: bool,
    remote_uid_next: u64,
    max_fetched_uid: Option<u32>,
) -> u64 {
    if !advance_forward_cursor {
        return remote_uid_next;
    }
    max_fetched_uid.map_or(remote_uid_next, |uid| {
        u64::from(uid).saturating_add(1).min(remote_uid_next)
    })
}

pub(crate) fn required_uid_validity(status: &ImapMailboxStatus) -> AppResult<u64> {
    status.uid_validity.ok_or_else(|| {
        AppError::validation(
            "IMAP_UIDVALIDITY_MISSING",
            "imap EXAMINE response did not include UIDVALIDITY",
        )
    })
}

pub(crate) fn required_uid_next(status: &ImapMailboxStatus) -> AppResult<u64> {
    status.uid_next.filter(|value| *value > 0).ok_or_else(|| {
        AppError::validation(
            "IMAP_UIDNEXT_MISSING",
            "imap EXAMINE response did not include UIDNEXT",
        )
    })
}

pub(crate) fn uidvalidity_changed(
    local: Option<&ImapFolderState>,
    remote_uid_validity: u64,
) -> bool {
    local
        .and_then(|state| state.uid_validity)
        .is_some_and(|uid_validity| uid_validity != remote_uid_validity)
}

pub(crate) fn sync_start_uid(local: Option<&ImapFolderState>, uidvalidity_reset: bool) -> u64 {
    if uidvalidity_reset {
        1
    } else {
        local.and_then(|state| state.uid_next).unwrap_or(1).max(1)
    }
}

pub(crate) fn condstore_changed_since(
    local: Option<&ImapFolderState>,
    remote_highest_modseq: Option<u64>,
) -> Option<u64> {
    let local_modseq = local.and_then(|state| state.highest_modseq)?;
    let remote_modseq = remote_highest_modseq?;
    (remote_modseq > local_modseq).then_some(local_modseq)
}
