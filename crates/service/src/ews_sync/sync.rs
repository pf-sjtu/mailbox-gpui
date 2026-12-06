use super::*;

#[allow(clippy::too_many_lines)]
pub(crate) async fn sync_exchange_account_batch(
    app: Option<AppHost>,
    account: &Account,
    database: &mailbox_storage::DbService,
    folder_filter: Option<Uuid>,
    folder_ids: Option<&[Uuid]>,
    history_backfill: bool,
    force_discovery: bool,
) -> Result<AccountSyncReportDto, String> {
    // 预算从函数入口开始计（含凭据/FindFolder），与外层超时同起点。
    let started = std::time::Instant::now();
    let account_id = account.id;
    let setup_account = account.clone();
    let (endpoint, username) = database
        .read(move |store| Ok(resolve_ews_endpoint_and_user(store, &setup_account)))
        .await
        .map_err(|e| e.to_string())??;
    let credential_account = account.clone();
    let auth =
        tokio::task::spawn_blocking(move || ews_auth_for_account(&credential_account, username))
            .await
            .map_err(|_| "EWS_CREDENTIAL_WORKER_FAILED".to_owned())??;

    let client = EwsClient::with_config(EwsConnectionConfig::new(endpoint))
        .map_err(|error| error.to_string())?;

    // 复用单次 FindFolder 发现结果；当指定了 folder_filter / 非空 folder_ids 且无需刷新目录时跳过远端发现。
    let has_explicit_target =
        folder_filter.is_some() || folder_ids.is_some_and(|ids| !ids.is_empty());
    let local_folders = database
        .read(move |store| store.list_remote_folders(account_id))
        .await
        .map_err(|e| e.to_string())?;
    let all_folders = if force_discovery
        || crate::runtime::discovery_due(account_id)
        || !has_explicit_target
        || local_folders.is_empty()
    {
        let remote = client
            .find_folders(&auth)
            .await
            .map_err(|e| e.to_string())?;
        let folders = database
            .write(move |store| Ok(persist_exchange_folder_tree(store, account_id, &remote)))
            .await
            .map_err(|e| e.to_string())??;
        crate::runtime::mark_discovered(account_id);
        folders
    } else {
        local_folders
    };
    let folders = select_target_folders(all_folders, folder_filter, folder_ids);
    let folder_total = folders.len();
    let mut reports = Vec::with_capacity(folder_total);

    // 预算按夹数缩放：EWS 单夹是 1~2 次 HTTP 往返，剩余不够就不再开始新夹。
    let budget = crate::runtime::sync_budget_for(folder_total);

    for (index, folder) in folders.iter().enumerate() {
        let remaining = budget.saturating_sub(started.elapsed());
        if remaining < Duration::from_secs(5) || (index > 0 && remaining < Duration::from_secs(10))
        {
            break;
        }
        if crate::app_lock_blocks_background_work() {
            reports.push(cancelled_folder_report(folder));
            break;
        }
        emit_sync_progress(
            app.as_ref(),
            SyncProgressEventDto {
                run_id: None,
                account_id: account_id.to_string(),
                phase: "folder".to_owned(),
                folder_name: Some(folder.name.clone()),
                folder_index: Some(index + 1),
                folder_total: Some(folder_total),
                inserted_so_far: None,
            },
        );
        let report = sync_folder_pages(
            database,
            &client,
            &auth,
            folder,
            history_backfill,
            remaining.min(crate::sync_commands::FOLDER_SYNC_TIMEOUT),
        )
        .await;
        if report
            .error
            .as_deref()
            .is_some_and(crate::runtime::authentication_rejected)
        {
            if reports.is_empty() && report.inserted == 0 {
                return Err(report.error.expect("authentication error"));
            }
            reports.push(report);
            break;
        }
        reports.push(report);
    }
    let total_inserted: usize = reports.iter().map(|r| r.inserted).sum();
    if !history_backfill
        && budget.saturating_sub(started.elapsed()) >= super::recipient_repair::BUDGET
        && folders.iter().zip(&reports).any(|(folder, report)| {
            folder.special_use == Some(SpecialUse::Inbox) && report.error.is_none()
        })
    {
        let repair_started = std::time::Instant::now();
        let repair = tokio::time::timeout(
            super::recipient_repair::BUDGET,
            super::recipient_repair::repair_batch(account_id, database, &client, &auth),
        )
        .await;
        mailbox_core::record_operation(
            "sync.ews.recipient_repair",
            repair_started.elapsed(),
            matches!(repair, Ok(Ok(()))),
        );
    }
    emit_sync_progress(
        app.as_ref(),
        SyncProgressEventDto {
            run_id: None,
            account_id: account_id.to_string(),
            phase: "done".to_owned(),
            folder_name: None,
            folder_index: Some(folder_total),
            folder_total: Some(folder_total),
            inserted_so_far: Some(total_inserted),
        },
    );

    Ok(AccountSyncReportDto {
        account_id: account_id.to_string(),
        folders_synced: reports.iter().filter(|r| r.error.is_none()).count(),
        total_inserted,
        folders: reports,
    })
}

/// 按 `folder_ids`（非空）或 `folder_filter` 过滤待同步目标夹，并将 Inbox 排在最前。
pub(crate) fn select_target_folders(
    mut folders: Vec<Folder>,
    folder_filter: Option<Uuid>,
    folder_ids: Option<&[Uuid]>,
) -> Vec<Folder> {
    if let Some(ids) = folder_ids.filter(|ids| !ids.is_empty()) {
        folders.retain(|f| ids.contains(&f.id));
    } else if let Some(folder) = folder_filter {
        folders.retain(|f| f.id == folder);
    }
    folders.sort_by_key(|f| f.special_use != Some(SpecialUse::Inbox));
    folders
}

fn cancelled_folder_report(folder: &Folder) -> FolderSyncReportDto {
    FolderSyncReportDto {
        folder_id: folder.id.to_string(),
        name: folder.name.clone(),
        inserted: 0,
        skipped_existing: 0,
        uidvalidity_reset: false,
        imap_reconciliation: None,
        error: Some("APP_LOCKED: sync cancelled".to_owned()),
    }
}

/// 将多夹拉取结果合并在单次写入事务中落库。
#[cfg(test)]
fn commit_folder_batches(
    store: &MailboxStore,
    account_id: Uuid,
    history_backfill: bool,
    batches: Vec<(Folder, Vec<EwsItem>)>,
) -> mailbox_core::AppResult<Vec<FolderSyncReportDto>> {
    let mut reports = Vec::with_capacity(batches.len());
    for (folder, items) in batches {
        let folder_id = folder.id;
        let is_new_delivery =
            !history_backfill && store.folder_delivery_baseline_ready(account_id, folder_id)?;
        let mut inserted = 0usize;
        let mut skipped = 0usize;
        let mut item_errors = Vec::new();
        for item in items {
            match upsert_ews_item_with_delivery(
                store,
                account_id,
                folder_id,
                &item,
                is_new_delivery,
            ) {
                Ok(true) => inserted += 1,
                Ok(false) => skipped += 1,
                Err(error) => {
                    if item_errors.len() < 5 {
                        item_errors.push(error);
                    }
                }
            }
        }
        if item_errors.is_empty() {
            store.mark_folder_delivery_baseline(account_id, folder_id)?;
        }
        reports.push(FolderSyncReportDto {
            folder_id: folder_id.to_string(),
            name: folder.name,
            inserted,
            skipped_existing: skipped,
            uidvalidity_reset: false,
            imap_reconciliation: None,
            error: (!item_errors.is_empty()).then(|| {
                format!(
                    "{} 封落库失败：{}",
                    item_errors.len(),
                    item_errors.join("; ")
                )
            }),
        });
    }
    Ok(reports)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_target_folders_filters_non_empty_folder_ids_and_orders_inbox_first() {
        let account_id = Uuid::new_v4();
        let sent = Folder {
            id: Uuid::new_v4(),
            account_id,
            name: "Sent".to_owned(),
            path: "sentitems".to_owned(),
            special_use: Some(SpecialUse::Sent),
            subscribed: true,
            parent_id: None,
        };
        let inbox = Folder {
            id: Uuid::new_v4(),
            account_id,
            name: "Inbox".to_owned(),
            path: "inbox".to_owned(),
            special_use: Some(SpecialUse::Inbox),
            subscribed: true,
            parent_id: None,
        };
        let drafts = Folder {
            id: Uuid::new_v4(),
            account_id,
            name: "Drafts".to_owned(),
            path: "drafts".to_owned(),
            special_use: Some(SpecialUse::Drafts),
            subscribed: true,
            parent_id: None,
        };
        let picked = select_target_folders(
            vec![sent.clone(), drafts.clone(), inbox.clone()],
            None,
            Some(&[sent.id, inbox.id]),
        );
        assert_eq!(picked.len(), 2);
        assert_eq!(picked[0].id, inbox.id);
        assert_eq!(picked[1].id, sent.id);

        // 空 folder_ids 不屏蔽全部文件夹
        let all = select_target_folders(vec![sent, drafts, inbox], None, Some(&[]));
        assert_eq!(all.len(), 3);
    }

    #[test]
    fn commit_folder_batches_merges_multiple_folders_in_one_store_pass() {
        let store = MailboxStore::open(":memory:").expect("store");
        let account_id = Uuid::new_v4();
        store
            .insert_account(&Account {
                id: account_id,
                email: "ews-batch@example.com".to_owned(),
                display_name: "EWS Batch".to_owned(),
                protocol: mailbox_core::ProtocolKind::Exchange,
                auth_type: mailbox_core::AuthType::Password,
                status: mailbox_core::AccountStatus::Active,
            })
            .expect("account");
        let folders = ensure_exchange_folders(&store, account_id).expect("folders");
        let inbox = folders[0].clone();
        let sent = folders[1].clone();
        let item_a = EwsItem {
            item_id: "AAMk.inbox.1".to_owned(),
            change_key: "ck-1".to_owned(),
            internet_message_id: None,
            subject: "Hello Inbox".to_owned(),
            preview: None,
            from: "alice@example.com".to_owned(),
            date_received: "2026-11-14T08:00:00Z".to_owned(),
            is_read: false,
            has_attachments: false,
        };
        let item_b = EwsItem {
            item_id: "AAMk.sent.1".to_owned(),
            change_key: "ck-2".to_owned(),
            internet_message_id: None,
            subject: "Hello Sent".to_owned(),
            preview: None,
            from: "me@example.com".to_owned(),
            date_received: "2026-11-14T09:00:00Z".to_owned(),
            is_read: true,
            has_attachments: false,
        };
        let reports = commit_folder_batches(
            &store,
            account_id,
            false,
            vec![(inbox, vec![item_a]), (sent, vec![item_b])],
        )
        .expect("commit");
        assert_eq!(reports.len(), 2);
        assert_eq!(reports[0].inserted, 1);
        assert_eq!(reports[1].inserted, 1);
    }
}
