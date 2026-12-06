use super::*;

pub(crate) fn reconciled_modseq(state: &ImapFolderState) -> Option<u64> {
    let json = serde_json::from_str::<serde_json::Value>(&state.cursor_json).ok()?;
    let committed = json.get("reconciled_modseq")?.as_u64()?;
    (committed > 0 && state.highest_modseq == Some(committed)).then_some(committed)
}

pub(crate) fn set_reconciled_modseq(state: &mut ImapFolderState, checkpoint: Option<u64>) {
    let mut cursor =
        serde_json::json!({ "last_uid": state.uid_next.unwrap_or(1).saturating_sub(1) });
    let checkpoint = checkpoint.filter(|value| *value > 0 && i64::try_from(*value).is_ok());
    if let Some(modseq) = checkpoint {
        cursor["reconciled_modseq"] = modseq.into();
    }
    state.highest_modseq = checkpoint;
    state.cursor_json = cursor.to_string();
}

pub(crate) async fn reconcile_apply_verified(
    db: &DbService,
    request: &ImapFolderSyncRequest<'_>,
    status: &ImapMailboxStatus,
    expected: ImapFolderState,
    verified: VerifiedImapReconciliation,
) -> AppResult<ImapReconcileReport> {
    abort_if_cancelled(request)?;
    let account_id = request.account_id;
    let mut state = expected.clone();
    set_reconciled_modseq(&mut state, status.highest_modseq);
    let committed = state.clone();
    let cancelled = request.cancelled;
    let (full, vanished, flags) = match verified {
        VerifiedImapReconciliation::Full { upper, flags } => (
            Some((
                upper,
                flags.iter().map(|row| row.uid).collect::<HashSet<_>>(),
            )),
            Vec::new(),
            flags,
        ),
        VerifiedImapReconciliation::Delta { vanished, flags } => (None, vanished, flags),
    };
    let condstore_replayed = full.is_none();
    let verified_mode = if condstore_replayed {
        VerifiedReconcileMode::Qresync
    } else {
        VerifiedReconcileMode::Full
    };
    let flags = flags
        .into_iter()
        .map(|row| (row.uid, row.seen, row.flagged))
        .collect::<Vec<_>>();
    let (deleted, flags_replayed, orphans) = db
        .write(move |store| {
            if cancelled.is_some_and(|cancel| cancel()) {
                return Err(AppError::validation(
                    "APP_LOCKED",
                    "sync cancelled because the app is locked",
                ));
            }
            store.commit_imap_verified_reconciliation(
                account_id,
                &expected,
                &committed,
                full.as_ref().map(|(upper, uids)| (*upper, uids)),
                &vanished,
                &flags,
            )
        })
        .await?;
    delete_orphan_blobs(request.blob_dir, &orphans);
    Ok(ImapReconcileReport {
        deleted,
        flags_replayed,
        condstore_replayed,
        verified_mode: Some(verified_mode),
        state,
    })
}

/// 对账一个 IMAP 文件夹的服务端删除与 flag 变更。
///
/// 删除检测使用完整 UID/FLAGS 集合比对；若本地和远端均有 `HIGHESTMODSEQ`，
/// 额外使用 `CHANGEDSINCE` 作为 CONDSTORE flag 回放路径。
///
/// # Errors
///
/// 当 IMAP 状态缺失、UIDVALIDITY 已变化、网络拉取失败或本地更新失败时返回错误。
pub async fn reconcile_imap_folder_changes(
    store: &MailboxStore,
    source: &dyn ImapSource,
    request: &ImapFolderSyncRequest<'_>,
) -> AppResult<ImapReconcileReport> {
    let status = source.examine(&request.auth, &request.folder.path).await?;
    abort_if_cancelled(request)?;
    let remote_uid_validity = required_uid_validity(&status)?;
    let remote_uid_next = required_uid_next(&status)?;
    let local = store.imap_folder_state(request.account_id, request.folder.id)?;
    if uidvalidity_changed(local.as_ref(), remote_uid_validity) {
        return Err(AppError::validation(
            "IMAP_UIDVALIDITY_CHANGED_REQUIRES_RESYNC",
            "imap uidvalidity changed; run incremental sync rebuild before reconciliation",
        ));
    }

    let forward_uid_next = local.as_ref().and_then(|state| state.uid_next).unwrap_or(1);
    let mappings =
        store.imap_uids_by_folder(request.account_id, request.folder.id, remote_uid_validity)?;
    if mappings.is_empty() || remote_uid_next <= 1 {
        let state = folder_state(
            request.folder.id,
            remote_uid_validity,
            forward_uid_next,
            status.highest_modseq,
            forward_uid_next.saturating_sub(1),
        );
        store.upsert_imap_folder_state(request.account_id, &state)?;
        return Ok(ImapReconcileReport {
            deleted: 0,
            flags_replayed: 0,
            condstore_replayed: false,
            verified_mode: None,
            state,
        });
    }

    // 关键：只对「本地已缓存 UID」做 FLAGS 查询，且单连接分批（O(本地)）。
    let local_uids = mappings.iter().map(|m| m.uid).collect::<Vec<_>>();
    let all_flags = source
        .fetch_uid_list_flags(&request.auth, &request.folder.path, &local_uids, None)
        .await?;
    abort_if_cancelled(request)?;
    let remote_uids = all_flags
        .iter()
        .map(|flags| flags.uid)
        .collect::<HashSet<_>>();
    let mut deleted = 0;
    for mapping in &mappings {
        if !remote_uids.contains(&mapping.uid) {
            let orphans = store.delete_message_collect_orphaned_blobs(mapping.message_id)?;
            delete_orphan_blobs(request.blob_dir, &orphans);
            deleted += 1;
        }
    }

    let changed_since = condstore_changed_since(local.as_ref(), status.highest_modseq);
    let (flag_rows, condstore_replayed) = if let Some(modseq) = changed_since {
        (
            source
                .fetch_uid_list_flags(
                    &request.auth,
                    &request.folder.path,
                    &local_uids,
                    Some(modseq),
                )
                .await?,
            true,
        )
    } else {
        (all_flags, false)
    };
    let flags_replayed = replay_flags(store, &mappings, flag_rows)?;
    let state = folder_state(
        request.folder.id,
        remote_uid_validity,
        forward_uid_next,
        status.highest_modseq,
        forward_uid_next.saturating_sub(1),
    );
    store.upsert_imap_folder_state(request.account_id, &state)?;
    Ok(ImapReconcileReport {
        deleted,
        flags_replayed,
        condstore_replayed,
        verified_mode: None,
        state,
    })
}

/// 通过 `DbService` 对账服务端删除和 flag 变化。
///
/// 网络拉取与 `SQLite` 写事务严格分离；所有本地变更均在 worker 的短闭包内执行。
///
/// # Errors
///
/// 当 IMAP 对账拉取、UIDVALIDITY 校验、取消检查或任一数据库事务失败时返回错误。
#[allow(
    clippy::too_many_lines,
    reason = "删除检测、CONDSTORE 回放和最终状态提交必须清晰保留顺序，拆分会分散对账事务边界"
)]
pub async fn reconcile_imap_folder_with_service(
    db: &DbService,
    source: &dyn ImapSource,
    request: &ImapFolderSyncRequest<'_>,
) -> AppResult<ImapReconcileReport> {
    let status = source.examine(&request.auth, &request.folder.path).await?;
    abort_if_cancelled(request)?;
    let remote_uid_validity = required_uid_validity(&status)?;
    let remote_uid_next = required_uid_next(&status)?;
    let account_id = request.account_id;
    let folder_id = request.folder.id;
    let local = db
        .read(move |store| store.imap_folder_state(account_id, folder_id))
        .await?;
    if uidvalidity_changed(local.as_ref(), remote_uid_validity) {
        return Err(AppError::validation(
            "IMAP_UIDVALIDITY_CHANGED_REQUIRES_RESYNC",
            "imap uidvalidity changed; run incremental sync rebuild before reconciliation",
        ));
    }
    let forward_uid_next = local.as_ref().and_then(|state| state.uid_next).unwrap_or(1);
    let local_uids = db
        .read(move |store| store.imap_reconcile_uids(account_id, folder_id, remote_uid_validity))
        .await?;
    if local_uids.is_empty() || remote_uid_next <= 1 {
        let state = folder_state(
            folder_id,
            remote_uid_validity,
            forward_uid_next,
            status.highest_modseq,
            forward_uid_next.saturating_sub(1),
        );
        let stored_state = state.clone();
        db.write(move |store| store.upsert_imap_folder_state(account_id, &stored_state))
            .await?;
        return Ok(ImapReconcileReport {
            deleted: 0,
            flags_replayed: 0,
            condstore_replayed: false,
            verified_mode: None,
            state,
        });
    }
    // 单会话：全量 flags（删除检测）+ 可选 CHANGEDSINCE（flag 回放）。
    let changed_since = condstore_changed_since(local.as_ref(), status.highest_modseq);
    let (all_flags, changed_flags) = source
        .reconcile_uid_list_flags(
            &request.auth,
            &request.folder.path,
            &local_uids,
            changed_since,
            request.batch_limit,
        )
        .await?;
    reconcile_apply_flags(db, request, &status, all_flags, changed_flags).await
}

/// 把已拉取的 flags 应用到本地：删除检测 + CONDSTORE/全量 flag 回放 + 状态提交。
///
/// 供 `sync_imap_folder_cycle` 在同会话拿到 `FolderCycleOutcome` 后直接落地，
/// 不重复 examine 与 FLAGS 拉取。语义与独立对账完全一致（同一状态/映射读取点）。
///
/// # Errors
///
/// 当本地事务、UIDVALIDITY 校验或取消检查失败时返回错误。
#[allow(
    clippy::too_many_lines,
    reason = "删除检测、CONDSTORE 回放和最终状态提交必须清晰保留顺序，拆分会分散对账事务边界"
)]
pub async fn reconcile_apply_flags(
    db: &DbService,
    request: &ImapFolderSyncRequest<'_>,
    status: &ImapMailboxStatus,
    all_flags: Vec<ImapUidFlags>,
    changed_flags: Option<Vec<ImapUidFlags>>,
) -> AppResult<ImapReconcileReport> {
    abort_if_cancelled(request)?;
    let remote_uid_validity = required_uid_validity(status)?;
    let remote_uid_next = required_uid_next(status)?;
    let account_id = request.account_id;
    let folder_id = request.folder.id;
    let local = db
        .read(move |store| store.imap_folder_state(account_id, folder_id))
        .await?;
    if uidvalidity_changed(local.as_ref(), remote_uid_validity) {
        return Err(AppError::validation(
            "IMAP_UIDVALIDITY_CHANGED_REQUIRES_RESYNC",
            "imap uidvalidity changed; run incremental sync rebuild before reconciliation",
        ));
    }
    // 对账只查询已有 UID，不能把未拉取的信封范围标为已覆盖。
    let forward_uid_next = local.as_ref().and_then(|state| state.uid_next).unwrap_or(1);
    let mappings = db
        .read(move |store| store.imap_uids_by_folder(account_id, folder_id, remote_uid_validity))
        .await?;
    if mappings.is_empty() || remote_uid_next <= 1 {
        let state = folder_state(
            folder_id,
            remote_uid_validity,
            forward_uid_next,
            status.highest_modseq,
            forward_uid_next.saturating_sub(1),
        );
        let stored_state = state.clone();
        db.write(move |store| store.upsert_imap_folder_state(account_id, &stored_state))
            .await?;
        return Ok(ImapReconcileReport {
            deleted: 0,
            flags_replayed: 0,
            condstore_replayed: false,
            verified_mode: None,
            state,
        });
    }
    let remote_uids = all_flags
        .iter()
        .map(|flags| flags.uid)
        .collect::<HashSet<_>>();
    let missing_ids = mappings
        .iter()
        .filter(|mapping| !remote_uids.contains(&mapping.uid))
        .map(|mapping| mapping.message_id)
        .collect::<Vec<_>>();
    let (deleted, orphans) = db
        .write(move |store| {
            let mut deleted = 0;
            let mut orphans = Vec::new();
            for message_id in missing_ids {
                orphans.extend(store.delete_message_collect_orphaned_blobs(message_id)?);
                deleted += 1;
            }
            Ok((deleted, orphans))
        })
        .await?;
    delete_orphan_blobs(request.blob_dir, &orphans);
    let (flag_rows, condstore_replayed) = match changed_flags {
        Some(rows) => (rows, true),
        None => (all_flags, false),
    };
    let state = folder_state(
        folder_id,
        remote_uid_validity,
        forward_uid_next,
        status.highest_modseq,
        forward_uid_next.saturating_sub(1),
    );
    let stored_state = state.clone();
    let flags_replayed = db
        .write(move |store| {
            let replayed = replay_flags(store, &mappings, flag_rows)?;
            store.upsert_imap_folder_state(account_id, &stored_state)?;
            Ok(replayed)
        })
        .await?;
    Ok(ImapReconcileReport {
        deleted,
        flags_replayed,
        condstore_replayed,
        verified_mode: None,
        state,
    })
}
