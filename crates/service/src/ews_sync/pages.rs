use super::*;
use mailbox_backends::ews::EwsFolderChange;

const STATE_KIND: &str = "ews-items";
const MAX_PAGES: usize = 8;

#[derive(Default, serde::Deserialize, serde::Serialize)]
enum Cursor {
    #[default]
    Initial,
    Delta {
        state: String,
        initialized: bool,
    },
    Find {
        offset: u32,
    },
}

pub(super) async fn sync_folder_pages(
    database: &mailbox_storage::DbService,
    client: &EwsClient,
    auth: &EwsAuth,
    folder: &Folder,
    history_backfill: bool,
    budget: Duration,
) -> FolderSyncReportDto {
    let mut report = FolderSyncReportDto {
        folder_id: folder.id.to_string(),
        name: folder.name.clone(),
        inserted: 0,
        skipped_existing: 0,
        uidvalidity_reset: false,
        imap_reconciliation: None,
        error: None,
    };
    if let Err(error) = sync_pages(
        database,
        client,
        auth,
        folder,
        history_backfill,
        budget,
        &mut report,
    )
    .await
    {
        report.error = Some(error);
    }
    report
}

#[allow(clippy::too_many_lines)]
async fn sync_pages(
    database: &mailbox_storage::DbService,
    client: &EwsClient,
    auth: &EwsAuth,
    folder: &Folder,
    history_backfill: bool,
    budget: Duration,
    report: &mut FolderSyncReportDto,
) -> Result<(), String> {
    let (account, folder_id) = (folder.account_id, folder.id);
    let stored = database
        .read(move |store| store.protocol_folder_sync_state(account, folder_id, STATE_KIND))
        .await
        .map_err(|error| error.to_string())?;
    let mut cursor: Cursor = stored
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(|error| error.to_string())?
        .unwrap_or_default();
    let mut reset = false;
    let (distinguished, remote_id) = folder
        .path
        .strip_prefix("ews:")
        .map_or((true, folder.path.as_str()), |id| (false, id));
    let deadline = tokio::time::Instant::now() + budget;
    for page in 0..MAX_PAGES {
        if crate::runtime::cancelled() {
            return Err("RUNTIME_CANCELLED".to_owned());
        }
        if tokio::time::Instant::now() >= deadline {
            break;
        }
        crate::runtime::diagnostic_stage(account, &format!("ews_page_{page}_start"));
        let (changes, next, complete, notify) = match &cursor {
            Cursor::Initial | Cursor::Delta { .. } => {
                let (state, initialized) = match &cursor {
                    Cursor::Delta { state, initialized } => (Some(state.as_str()), *initialized),
                    _ => (None, false),
                };
                let result = tokio::time::timeout_at(
                    deadline,
                    client.sync_folder_items(auth, remote_id, distinguished, state, EWS_PAGE_SIZE),
                )
                .await;
                let page = match result {
                    Ok(Ok(page)) => page,
                    Ok(Err(error)) => {
                        let error = error.to_string();
                        if state.is_some() && !reset && error.contains("ErrorInvalidSyncStateData")
                        {
                            reset = true;
                            cursor = Cursor::Initial;
                            continue;
                        }
                        if error.contains("ErrorNotSupported")
                            || error.contains("ErrorInvalidOperation")
                            || error.contains("ErrorUnsupportedPathForQuery")
                        {
                            cursor = Cursor::Find { offset: 0 };
                            continue;
                        }
                        return Err(error);
                    }
                    Err(_) => break,
                };
                if !page.complete && state == Some(page.state.as_str()) {
                    return Err("EWS 增量页没有推进同步状态".to_owned());
                }
                let next = Cursor::Delta {
                    state: page.state,
                    initialized: initialized || page.complete,
                };
                (page.changes, next, page.complete, initialized)
            }
            Cursor::Find { offset } => {
                let fetch = async {
                    if distinguished {
                        client
                            .find_items(auth, remote_id, EWS_PAGE_SIZE, *offset)
                            .await
                    } else {
                        client
                            .find_items_by_folder_id(auth, remote_id, EWS_PAGE_SIZE, *offset)
                            .await
                    }
                };
                let Ok(items) = tokio::time::timeout_at(deadline, fetch).await else {
                    break;
                };
                let items = items.map_err(|error| error.to_string())?;
                let count = u32::try_from(items.len()).map_err(|error| error.to_string())?;
                let complete = count < EWS_PAGE_SIZE;
                let next = Cursor::Find {
                    offset: if complete {
                        0
                    } else {
                        offset.saturating_add(count)
                    },
                };
                (
                    items.into_iter().map(EwsFolderChange::Upsert).collect(),
                    next,
                    complete,
                    *offset == 0,
                )
            }
        };
        if crate::runtime::cancelled() {
            return Err("RUNTIME_CANCELLED".to_owned());
        }
        let encoded = serde_json::to_string(&next).map_err(|error| error.to_string())?;
        let allow_notification = notify && !history_backfill;
        let (inserted, skipped, orphaned_blobs) = database
            .write(move |store| {
                let delivery = allow_notification
                    && store.folder_delivery_baseline_ready(account, folder_id)?;
                let counts = apply_changes(store, account, folder_id, changes, delivery)?;
                if complete {
                    store.mark_folder_delivery_baseline(account, folder_id)?;
                }
                // 如果写入中断，游标保留上一页。固定 ID 的落库和删除可安全重放。
                store.set_protocol_folder_sync_state(account, folder_id, STATE_KIND, &encoded)?;
                Ok(counts)
            })
            .await
            .map_err(|error| error.to_string())?;
        report.inserted += inserted;
        report.skipped_existing += skipped;
        if !orphaned_blobs.is_empty() {
            tokio::task::spawn_blocking(move || {
                if let Ok(paths) = mailbox_core::AppPaths::default_paths()
                    && let Ok(blobs) = mailbox_storage::BlobStore::open_app_blobs(&paths)
                {
                    let _ = blobs.delete_refs(&orphaned_blobs);
                }
            })
            .await
            .map_err(|error| error.to_string())?;
        }
        cursor = next;
        crate::runtime::diagnostic_stage(account, &format!("ews_page_{page}_done"));
        if complete {
            return Ok(());
        }
    }
    Ok(())
}

pub(super) fn apply_changes(
    store: &MailboxStore,
    account: Uuid,
    folder: Uuid,
    changes: Vec<EwsFolderChange>,
    delivery: bool,
) -> mailbox_core::AppResult<(usize, usize, Vec<String>)> {
    let mut inserted = 0;
    let mut skipped = 0;
    let mut orphaned = Vec::new();
    for change in changes {
        match change {
            EwsFolderChange::Upsert(item) => {
                if upsert_ews_item_with_delivery(store, account, folder, &item, delivery)
                    .map_err(|error| mailbox_core::AppError::validation("EWS_SYNC_ITEM", error))?
                {
                    inserted += 1;
                } else {
                    skipped += 1;
                }
            }
            EwsFolderChange::Delete(item_id) => {
                if let Some(message) = store.local_message_id_for_ews_item(account, &item_id)?
                    && store
                        .protocol_remote_message_change_allowed(account, folder, message, true)?
                {
                    orphaned.extend(store.delete_message_collect_orphaned_blobs(message)?);
                }
            }
            EwsFolderChange::ReadFlag { item_id, is_read } => {
                if let Some(message) = store.local_message_id_for_ews_item(account, &item_id)?
                    && store
                        .protocol_remote_message_change_allowed(account, folder, message, false)?
                {
                    if store.ews_item_id(message)?.is_none() {
                        store.set_ews_item_id(message, &item_id)?;
                    }
                    store.update_message_flags(message, Some(is_read), None)?;
                }
            }
        }
    }
    orphaned.retain(|reference| !reference.starts_with(EWS_BODY_REF_PREFIX));
    Ok((
        inserted,
        skipped,
        store.filter_orphaned_blob_refs(&orphaned)?,
    ))
}
