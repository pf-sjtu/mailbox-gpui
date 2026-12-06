use super::*;

/// 通过专属 `SQLite` worker 同步一个 IMAP 文件夹。
///
/// 此生产路径在网络 await 之间只提交短 DB job，并要求 source 的 visitor 在
/// 区间拉取或 `SEARCH`+拉取期间复用其 IMAP 会话；首次、回溯和大空洞均沿用
/// 同一套时间窗选择语义。
///
/// # Errors
///
/// 当 IMAP 预检查、拉取、UIDVALIDITY 复核、取消检查或任一短数据库事务失败时返回错误。
pub async fn sync_imap_folder_with_service(
    db: &DbService,
    source: &dyn ImapSource,
    request: &ImapFolderSyncRequest<'_>,
) -> AppResult<ImapSyncReport> {
    let mut consumer = build_folder_consumer(db, request, false).await?;
    let status = source
        .visit_folder_envelopes(
            &request.auth,
            &request.folder.path,
            request.batch_limit.clamp(1, DEFAULT_IMAP_BATCH_LIMIT),
            &mut consumer,
        )
        .await?;
    finalize_folder_sync(db, request, consumer, &status).await
}

/// 例行文件夹周期：**一次调用**完成信封同步 + flags 对账。
///
/// `reconcile_enabled=false`（Junk/Trash 由调用方判定）只跳过对账；
/// `UIDVALIDITY` 重置时按旧语义返回对账错误码但保留信封同步结果。
///
/// # Errors
///
/// 当会话、`EXAMINE`、信封拉取、FLAGS 拉取或本地事务失败时返回错误。
pub async fn sync_imap_folder_cycle(
    db: &DbService,
    source: &dyn ImapSource,
    request: &ImapFolderSyncRequest<'_>,
    reconcile_enabled: bool,
) -> AppResult<(ImapSyncReport, Option<AppResult<ImapReconcileReport>>)> {
    let mut consumer = build_folder_consumer(db, request, reconcile_enabled).await?;
    let outcome = source
        .visit_folder_cycle(
            &request.auth,
            &request.folder.path,
            request.batch_limit.clamp(1, DEFAULT_IMAP_BATCH_LIMIT),
            &mut consumer,
        )
        .await?;
    finalize_folder_cycle(db, request, consumer, outcome, reconcile_enabled).await
}

/// 构建 `EXAMINE` 后的信封消费器（会话开始前的本地游标快照 + 投递基线）。
pub(crate) async fn build_folder_consumer(
    db: &DbService,
    request: &ImapFolderSyncRequest<'_>,
    reconcile_enabled: bool,
) -> AppResult<ServiceEnvelopeBatchConsumer> {
    let account_id = request.account_id;
    let folder_id = request.folder.id;
    let local = db
        .read(move |store| store.imap_folder_state(account_id, folder_id))
        .await?;
    let delivery_baseline_ready = db
        .read(move |store| store.folder_delivery_baseline_ready(account_id, folder_id))
        .await?;
    Ok(ServiceEnvelopeBatchConsumer {
        db: db.clone(),
        account_id,
        folder_id,
        local_state: local,
        history_backfill: request.history_backfill,
        lookback: request.initial_lookback_days.filter(|days| *days > 0),
        delivery_baseline_ready,
        cancelled: request.cancelled,
        reconcile_enabled,
        reconcile_planned: false,
        uid_validity: 0,
        highest_modseq: None,
        remote_uid_next: 0,
        uidvalidity_reset: false,
        orphan_blob_refs: Vec::new(),
        tail_or_skip: false,
        advance_forward_cursor: true,
        is_new_delivery: false,
        expected_cursor: None,
        inserted: 0,
        skipped_existing: 0,
        max_fetched_uid: None,
    })
}

/// 收尾：游标提交 + 投递基线标记 + 构造同步报告。
pub(crate) async fn finalize_folder_sync(
    db: &DbService,
    request: &ImapFolderSyncRequest<'_>,
    consumer: ServiceEnvelopeBatchConsumer,
    status: &ImapMailboxStatus,
) -> AppResult<ImapSyncReport> {
    abort_if_cancelled(request)?;
    delete_orphan_blobs(request.blob_dir, &consumer.orphan_blob_refs);
    let account_id = request.account_id;
    let folder_id = request.folder.id;
    let remote_uid_next = consumer.remote_uid_next;
    let final_uid_next = if consumer.tail_or_skip {
        remote_uid_next
    } else if consumer.advance_forward_cursor {
        cursor_uid_next(true, remote_uid_next, consumer.max_fetched_uid)
    } else {
        consumer
            .local_state
            .as_ref()
            .and_then(|state| state.uid_next)
            .unwrap_or(remote_uid_next)
    };
    let mut state = folder_state(
        folder_id,
        consumer.uid_validity,
        final_uid_next,
        status.highest_modseq,
        final_uid_next.saturating_sub(1),
    );
    consumer.preserve_reconcile_checkpoint(&mut state);
    let expected = consumer.expected_cursor.clone();
    let committed_state = state.clone();
    db.write(move |store| {
        store.commit_imap_envelope_batch_with_delivery_if_cursor(
            account_id,
            &committed_state,
            &[],
            false,
            expected.as_ref(),
        )
    })
    .await?;
    mark_delivery_baseline_after_success(db, account_id, folder_id).await?;
    Ok(ImapSyncReport {
        inserted: consumer.inserted,
        skipped_existing: consumer.skipped_existing,
        uidvalidity_reset: consumer.uidvalidity_reset,
        state,
    })
}

/// 收尾并把同会话拉到的 flags 落地为对账报告。
pub(crate) async fn finalize_folder_cycle(
    db: &DbService,
    request: &ImapFolderSyncRequest<'_>,
    consumer: ServiceEnvelopeBatchConsumer,
    outcome: FolderCycleOutcome,
    reconcile_enabled: bool,
) -> AppResult<(ImapSyncReport, Option<AppResult<ImapReconcileReport>>)> {
    let reconcile_planned = consumer.reconcile_planned;
    let uidvalidity_reset = consumer.uidvalidity_reset;
    let mut sync_report = finalize_folder_sync(db, request, consumer, &outcome.status).await?;
    let reconcile = if let Some(verified) = outcome.verified_reconciliation {
        let result = reconcile_apply_verified(
            db,
            request,
            &outcome.status,
            sync_report.state.clone(),
            verified,
        )
        .await;
        if let Ok(report) = &result {
            sync_report.state.clone_from(&report.state);
        }
        Some(result)
    } else if reconcile_planned {
        Some(
            reconcile_apply_flags(
                db,
                request,
                &outcome.status,
                outcome.all_flags,
                outcome.changed_flags,
            )
            .await,
        )
    } else if !reconcile_enabled {
        None
    } else {
        // 与旧两步路径语义一致：UIDVALIDITY 重置后本应报错要求重同步。
        uidvalidity_reset.then(|| {
            Err(AppError::validation(
                "IMAP_UIDVALIDITY_CHANGED_REQUIRES_RESYNC",
                "imap uidvalidity changed; run incremental sync rebuild before reconciliation",
            ))
        })
    };
    Ok((sync_report, reconcile))
}

/// 同步一个 IMAP 文件夹的新邮件。
///
/// # Errors
///
/// 当 IMAP 状态缺失、网络拉取失败或本地事务提交失败时返回错误。
///
/// 增量同步编排不宜拆散。
#[allow(clippy::too_many_lines)]
pub async fn sync_imap_folder_incremental(
    store: &MailboxStore,
    source: &dyn ImapSource,
    request: &ImapFolderSyncRequest<'_>,
) -> AppResult<ImapSyncReport> {
    let timer = mailbox_core::Timer::start();
    let batch_limit = request.batch_limit.clamp(1, DEFAULT_IMAP_BATCH_LIMIT);
    let status = source.examine(&request.auth, &request.folder.path).await?;
    abort_if_cancelled(request)?;
    let remote_uid_validity = required_uid_validity(&status)?;
    let remote_uid_next = required_uid_next(&status)?;
    let local = store.imap_folder_state(request.account_id, request.folder.id)?;
    let uidvalidity_reset = uidvalidity_changed(local.as_ref(), remote_uid_validity);
    if uidvalidity_reset {
        let (_n, orphans) = store.purge_imap_folder_messages_collect_orphaned_blobs(
            request.account_id,
            request.folder.id,
        )?;
        delete_orphan_blobs(request.blob_dir, &orphans);
    }

    let lookback = request.initial_lookback_days.filter(|days| *days > 0);
    let is_first_pass = local.is_none() || uidvalidity_reset;
    let start_uid = sync_start_uid(local.as_ref(), uidvalidity_reset);
    let final_uid_exclusive = remote_uid_next;
    // 大空洞（例如旧游标卡在 1、远端 UIDNEXT 很大）禁止 1..UIDNEXT 全扫，改 SEARCH SINCE。
    let large_catch_up = !request.history_backfill
        && lookback.is_some()
        && final_uid_exclusive.saturating_sub(start_uid) > 2_000;
    // 高效路径：首次 / 回溯 / 大空洞补齐 → UID SEARCH SINCE，只 FETCH 命中 UID。
    if (is_first_pass || request.history_backfill || large_catch_up) && lookback.is_some() {
        let days = lookback.unwrap_or(30);
        let report = sync_folder_by_search_since(
            store,
            source,
            request,
            &status,
            remote_uid_validity,
            remote_uid_next,
            days,
            batch_limit,
            // 首次/大空洞前向推进；纯历史回溯保留原游标语义
            is_first_pass || large_catch_up || !request.history_backfill,
            is_first_pass,
            large_catch_up,
            uidvalidity_reset,
        )
        .await?;
        timer.record("sync.folder", true);
        return Ok(report);
    }
    if start_uid >= final_uid_exclusive {
        let state = folder_state(
            request.folder.id,
            remote_uid_validity,
            remote_uid_next,
            status.highest_modseq,
            final_uid_exclusive.saturating_sub(1),
        );
        store.upsert_imap_folder_state(request.account_id, &state)?;
        timer.record("sync.folder", true);
        return Ok(ImapSyncReport {
            inserted: 0,
            skipped_existing: 0,
            uidvalidity_reset,
            state,
        });
    }

    let mut inserted = 0;
    let mut skipped_existing = 0;
    let is_new_delivery = local.as_ref().and_then(|state| state.uid_next).is_some()
        && !request.history_backfill
        && !uidvalidity_reset;
    let mut expected_cursor = local.clone();
    let mut next_uid = u32_from_u64(start_uid)?;
    let final_uid = u32_from_u64(final_uid_exclusive.saturating_sub(1))?;
    while next_uid <= final_uid {
        let end_uid = next_uid
            .saturating_add(batch_limit)
            .saturating_sub(1)
            .min(final_uid);
        // 每次网络返回最多一个小 Vec，随后立即转换并提交，绝不聚合整邮箱 payload。
        let chunk = source
            .fetch_uid_envelope_batch(&request.auth, &request.folder.path, next_uid, end_uid)
            .await?;
        abort_if_cancelled(request)?;
        let (rows, skipped) = new_message_rows(store, request, remote_uid_validity, chunk.clone())?;
        skipped_existing += skipped;
        let last_uid = chunk
            .iter()
            .map(|envelope| u64::from(envelope.uid))
            .max()
            .unwrap_or(u64::from(end_uid));
        let interim = folder_state(
            request.folder.id,
            remote_uid_validity,
            last_uid.saturating_add(1),
            status.highest_modseq,
            last_uid,
        );
        inserted += rows.len();
        store.commit_sized_imap_envelope_batch(
            request.account_id,
            &interim,
            &rows,
            is_new_delivery,
            expected_cursor.as_ref(),
        )?;
        expected_cursor = Some(interim);
        if end_uid == u32::MAX {
            break;
        }
        next_uid = end_uid.saturating_add(1);
    }

    let state = folder_state(
        request.folder.id,
        remote_uid_validity,
        remote_uid_next,
        status.highest_modseq,
        final_uid_exclusive.saturating_sub(1),
    );
    store.commit_imap_envelope_batch_with_delivery_if_cursor(
        request.account_id,
        &state,
        &[],
        false,
        expected_cursor.as_ref(),
    )?;
    timer.record("sync.folder", true);
    Ok(ImapSyncReport {
        inserted,
        skipped_existing,
        uidvalidity_reset,
        state,
    })
}

/// 根据 IDLE/fake-idle 触发执行单文件夹增量同步。
///
/// # Errors
///
/// 当触发的文件夹与请求文件夹不一致，或增量同步失败时返回错误。
pub async fn sync_imap_folder_from_idle_trigger(
    store: &MailboxStore,
    source: &dyn ImapSource,
    request: &ImapFolderSyncRequest<'_>,
    trigger: IdleSyncTrigger,
) -> AppResult<ImapSyncReport> {
    if trigger.folder_id != request.folder.id {
        return Err(AppError::validation(
            "IDLE_TRIGGER_FOLDER_MISMATCH",
            format!(
                "idle trigger folder {} does not match request folder {}",
                trigger.folder_id, request.folder.id
            ),
        ));
    }
    sync_imap_folder_incremental(store, source, request).await
}
