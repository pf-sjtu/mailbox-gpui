use super::*;

/// 用 `UID SEARCH SINCE` 限定时间窗，再分批 `UID FETCH` 命中 UID（避免从 UID 1 全量扫）。
/// 生产路径在**单 IMAP 会话**内完成 SEARCH+FETCH，避免每批重新登录。
///
/// IMAP SEARCH 开关与调用点一一对应。
#[allow(clippy::too_many_arguments)]
#[allow(clippy::fn_params_excessive_bools)]
pub(crate) async fn sync_folder_by_search_since(
    store: &MailboxStore,
    source: &dyn ImapSource,
    request: &ImapFolderSyncRequest<'_>,
    status: &ImapMailboxStatus,
    remote_uid_validity: u64,
    remote_uid_next: u64,
    lookback_days: u32,
    batch_limit: u32,
    advance_forward_cursor: bool,
    is_first_pass: bool,
    large_catch_up: bool,
    uidvalidity_reset: bool,
) -> AppResult<ImapSyncReport> {
    let since = imap_since_date_days_ago(lookback_days);
    let max_uids = search_since_max_uids(request.history_backfill, is_first_pass, large_catch_up);
    let mut uids = source
        .uid_search_since(&request.auth, &request.folder.path, &since)
        .await?;
    abort_if_cancelled(request)?;
    limit_search_uids(&mut uids, remote_uid_next, max_uids);
    let highest_modseq = status.highest_modseq;

    let mut inserted = 0;
    let mut skipped_existing = 0;
    let is_new_delivery = store
        .imap_folder_state(request.account_id, request.folder.id)?
        .and_then(|state| state.uid_next)
        .is_some()
        && !request.history_backfill
        && !uidvalidity_reset;
    let mut max_fetched_uid = None;
    let mut expected_cursor = store.imap_folder_state(request.account_id, request.folder.id)?;
    // UID 列表不是邮件 payload；信封严格按 <=100 条网络拉取并立即提交。
    for uid_chunk in uids.chunks(batch_limit as usize) {
        let existing = store.imap_existing_uids(
            request.account_id,
            request.folder.id,
            remote_uid_validity,
            uid_chunk,
        )?;
        skipped_existing += existing.len();
        let pending: Vec<_> = uid_chunk
            .iter()
            .copied()
            .filter(|uid| !existing.contains(uid))
            .collect();
        if pending.is_empty() {
            continue;
        }
        let chunk = source
            .fetch_uid_list_envelopes(&request.auth, &request.folder.path, &pending)
            .await?;
        abort_if_cancelled(request)?;
        let (rows, skipped) = new_message_rows(store, request, remote_uid_validity, chunk.clone())?;
        skipped_existing += skipped;
        inserted += rows.len();
        let batch_max_uid = chunk.iter().map(|envelope| envelope.uid).max();
        max_fetched_uid = max_fetched_uid.max(batch_max_uid);
        let last_uid = chunk.last().map_or(0, |e| e.uid);
        let interim = folder_state(
            request.folder.id,
            remote_uid_validity,
            if advance_forward_cursor {
                cursor_uid_next(true, remote_uid_next, batch_max_uid)
            } else {
                store
                    .imap_folder_state(request.account_id, request.folder.id)?
                    .and_then(|s| s.uid_next)
                    .unwrap_or(remote_uid_next)
            },
            highest_modseq,
            u64::from(last_uid),
        );
        store.commit_sized_imap_envelope_batch(
            request.account_id,
            &interim,
            &rows,
            is_new_delivery,
            expected_cursor.as_ref(),
        )?;
        expected_cursor = Some(interim);
    }

    let final_uid_next = if advance_forward_cursor {
        cursor_uid_next(true, remote_uid_next, max_fetched_uid)
    } else {
        store
            .imap_folder_state(request.account_id, request.folder.id)?
            .and_then(|s| s.uid_next)
            .unwrap_or(remote_uid_next)
    };
    let state = folder_state(
        request.folder.id,
        remote_uid_validity,
        final_uid_next,
        highest_modseq,
        final_uid_next.saturating_sub(1),
    );
    store.commit_imap_envelope_batch_with_delivery_if_cursor(
        request.account_id,
        &state,
        &[],
        false,
        expected_cursor.as_ref(),
    )?;
    Ok(ImapSyncReport {
        inserted,
        skipped_existing,
        uidvalidity_reset,
        state,
    })
}

fn limit_search_uids(uids: &mut Vec<u32>, remote_uid_next: u64, max_uids: Option<usize>) {
    // SEARCH 执行时可能已经收到新信，留给正常向前游标处理。
    uids.retain(|uid| u64::from(*uid) < remote_uid_next);
    uids.sort_unstable();
    uids.dedup();
    if let Some(max) = max_uids.filter(|max| *max > 0)
        && uids.len() > max
    {
        *uids = uids.split_off(uids.len() - max);
    }
}
