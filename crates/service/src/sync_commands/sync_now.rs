use super::*;
use mailbox_sync::imap::VerifiedReconcileMode;

#[cfg(test)]
#[path = "sync_now_tests.rs"]
mod tests;

enum DiscoveryOutcome<T> {
    Fresh(T),
    Cached,
}

async fn discover_or_cached<T>(
    discovery: impl std::future::Future<Output = mailbox_core::AppResult<T>>,
    timeout: Duration,
    force: bool,
    cached_scope: bool,
    mut check: impl FnMut() -> Result<(), String>,
) -> Result<DiscoveryOutcome<T>, String> {
    check()?;
    let outcome = tokio::time::timeout(timeout, discovery).await;
    check()?;
    match outcome {
        Ok(Ok(folders)) => Ok(DiscoveryOutcome::Fresh(folders)),
        Ok(Err(mailbox_core::AppError::Network {
            retryable: true, ..
        }))
        | Err(_)
            if !force && cached_scope =>
        {
            Ok(DiscoveryOutcome::Cached)
        }
        Ok(Err(error)) => Err(error.to_string()),
        Err(_) => Err("IMAP_LIST_TIMEOUT".to_owned()),
    }
}

fn discovery_required(force: bool, due: bool, cached_scope: bool) -> bool {
    force || due || !cached_scope
}

fn cached_discovery_scope(
    folders: &[Folder],
    folder_filter: Option<Uuid>,
    folder_ids: Option<&[Uuid]>,
    subscribed_only: bool,
) -> bool {
    if let Some(only) = folder_filter {
        return folders.iter().any(|folder| folder.id == only);
    }
    if let Some(ids) = folder_ids {
        return !ids.is_empty()
            && ids
                .iter()
                .all(|id| folders.iter().any(|folder| folder.id == *id));
    }
    folders.iter().any(|folder| {
        (!subscribed_only || folder.subscribed) && !should_skip_routine_folder_sync(folder)
    })
}

/// 立即同步一个账户：发现文件夹并对每个文件夹做增量信封同步。
///
/// # Errors
///
/// 当账户/配置/凭据缺失、登录失败或本地库写入失败时返回错误字符串。
pub async fn account_sync_now(
    request: AccountSyncRequestDto,
) -> Result<AccountSyncReportDto, String> {
    crate::network_policy::require_network_access_str()?;
    crate::require_app_unlocked()?;
    crate::runtime::sync_compat(request).await
}

/// 在阻塞线程上用全新 current-thread runtime 驱动 async 同步逻辑。
///
/// `MailboxStore` 内部的 rusqlite 连接 `!Sync`，跨 await 持有会让 future 失去 `Send`，
/// 无法直接作为 跨线程异步调用返回；放进 current-thread runtime 即可绕开该约束。
pub(crate) async fn run_blocking<F, Fut, T>(work: F) -> Result<T, String>
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = Result<T, String>>,
    T: Send + 'static,
{
    crate::platform::spawn_blocking(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        // 先拿结果再强制收 runtime：reqwest 连接池在 current-thread runtime
        // drop 时偶发无限等待，前端表现为进度已到 Sent/done 却仍卡数分钟。
        let result = runtime.block_on(work());
        runtime.shutdown_timeout(Duration::from_secs(2));
        result
    })
    .await
    .map_err(|error| error.to_string())?
}

#[allow(clippy::too_many_lines)]
pub(crate) async fn sync_account_inner(
    app: Option<AppHost>,
    account_id: Uuid,
    lookback_days: Option<u32>,
    history_backfill: bool,
    folder_filter: Option<Uuid>,
    folder_ids: Option<Vec<Uuid>>,
    force_discovery: bool,
) -> Result<AccountSyncReportDto, String> {
    crate::network_policy::require_network_access_str()?;
    // 预算从函数入口开始计：登录/凭据/目录发现都吃这份预算，与外层超时同起点。
    let started = std::time::Instant::now();
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let database = crate::database::service().map_err(|e| e.to_string())?;
    crate::runtime::diagnostic_stage(account_id, "database_ready");
    let requested_ids: Vec<_> = folder_filter
        .into_iter()
        .chain(folder_ids.as_deref().unwrap_or_default().iter().copied())
        .collect();
    let account = database
        .read(move |store| {
            let account = load_account(store, account_id).and_then(|account| {
                validate_remote_folder_scope(store, &account, &requested_ids)?;
                Ok(account)
            });
            Ok(account)
        })
        .await
        .map_err(|e| e.to_string())??;
    match account.protocol {
        ProtocolKind::Exchange => {
            let server_config = database
                .read(move |store| store.account_server_config(account_id))
                .await
                .map_err(|e| e.to_string())?;
            if super::body::is_graph_server_config(server_config.as_ref()) {
                return Err(super::body::protocol_not_implemented_error("Graph"));
            }
            return crate::ews_sync::sync_exchange_account_batch(
                app,
                &account,
                database,
                folder_filter,
                folder_ids.as_deref(),
                history_backfill,
                force_discovery,
            )
            .await;
        }
        ProtocolKind::TempEmail => {
            return super::body::sync_tempmail_branch(app.as_ref(), account_id).await;
        }
        ProtocolKind::Pop3Smtp => {
            return super::parse::sync_pop3_branch(app.as_ref(), database, &account).await;
        }
        ProtocolKind::Jmap => {
            return super::jmap_sync::sync_jmap_branch(app.as_ref(), database, &account).await;
        }
        ProtocolKind::ImapSmtp => {}
    }
    let setup_account = account.clone();
    crate::runtime::diagnostic_stage(account_id, "prepare_connection");
    let (server_config, client) = database
        .write(move |store| {
            Ok((|| -> Result<_, String> {
                let config = load_or_infer_server_config(store, &setup_account)?;
                let client = build_imap_client(account_id, &config, store)?;
                Ok((config, client))
            })())
        })
        .await
        .map_err(|e| e.to_string())??;
    let username = login_username(&account, &server_config);
    crate::runtime::diagnostic_stage(account_id, "resolve_credentials");
    // OAuth：收信前必须 refresh access（约 1h 过期）；此前只读 keyring 会导致 AUTHENTICATE failed
    let credential_account = account.clone();
    let credentials = tokio::task::spawn_blocking(move || {
        resolve_imap_credentials_fresh(account_id, &credential_account)
    })
    .await
    .map_err(|_| "CREDENTIAL_WORKER_FAILED".to_owned())??;
    crate::runtime::diagnostic_stage(account_id, "credentials_ready");
    let auth = ImapAuth {
        username: &username,
        secret: &credentials.secret,
        secret_kind: credentials.secret_kind,
    };
    // LIST 和本批各文件夹复用同一认证会话。
    let mut shared_session = SharedImapSession::new(&client, &auth);

    // 发现服务端文件夹并落库（按 account_id+path 去重，保留已有本地 id）。
    let mut folders = database
        .read(move |store| store.list_remote_folders(account_id))
        .await
        .map_err(|error| error.to_string())?;
    let preferences = mailbox_core::AppConfig::load_from_paths(&paths)
        .map_err(|e| e.to_string())?
        .sync
        .unwrap_or_default();
    let cached_scope = cached_discovery_scope(
        &folders,
        folder_filter,
        folder_ids.as_deref(),
        preferences.sync_subscribed_only,
    );
    if discovery_required(
        force_discovery,
        crate::runtime::discovery_due(account_id),
        cached_scope,
    ) {
        crate::runtime::diagnostic_stage(account_id, "discover");
        let outcome = discover_or_cached(
            shared_session.discover_folders(),
            NETWORK_TIMEOUT,
            force_discovery,
            cached_scope,
            || {
                if crate::runtime::cancelled() {
                    return Err("RUNTIME_CANCELLED".to_owned());
                }
                if crate::app_lock_blocks_background_work() {
                    return Err("APP_LOCKED: sync cancelled".to_owned());
                }
                Ok(())
            },
        )
        .await?;
        match outcome {
            DiscoveryOutcome::Fresh(discovered) => {
                folders = database
                    .write(move |store| {
                        store.persist_imap_folder_discovery(account_id, &discovered)?;
                        store.list_remote_folders(account_id)
                    })
                    .await
                    .map_err(|e| e.to_string())?;
                crate::runtime::mark_discovered(account_id);
                crate::runtime::diagnostic_stage(account_id, "discovered");
            }
            DiscoveryOutcome::Cached => {
                // 超时可能留下半条 LIST 响应，绝不能把该连接带入 EXAMINE/FETCH。
                shared_session.discard();
                crate::runtime::defer_discovery(account_id);
                crate::runtime::diagnostic_stage(account_id, "discovery_deferred_using_cache");
                mailbox_core::record_operation(
                    "sync.imap.discovery_cached_fallback",
                    Duration::ZERO,
                    true,
                );
            }
        }
    }

    folders.sort_by_key(|f| f.special_use != Some(SpecialUse::Inbox));
    if preferences.sync_subscribed_only && folder_filter.is_none() && folder_ids.is_none() {
        folders.retain(|f| f.subscribed);
    }
    if let Some(only) = folder_filter {
        folders.retain(|folder| folder.id == only);
        if folders.is_empty() {
            return Err(format!("folder not found: {only}"));
        }
    } else if let Some(ids) = folder_ids {
        // 批任务显式指定集合：不再套用例行跳过/订阅过滤（调度侧已过滤）。
        folders.retain(|folder| ids.contains(&folder.id));
        if folders.is_empty() {
            return Err("folder not found in batch".to_owned());
        }
    } else {
        // 例行同步跳过机器/临时夹（Out-<UUID>、tmpaliases、QQ「其他文件夹」等）。
        // Junk/Trash 必须同步：否则侧栏有夹、列表恒空（Outlook 等尤为明显）。
        folders.retain(|folder| !should_skip_routine_folder_sync(folder));
    }
    let mut reports = Vec::with_capacity(folders.len());
    let mut total_inserted = 0;
    let mut folders_synced = 0;
    let folder_total = folders.len();
    // 本任务预算：按夹数缩放（不再用固定 60s），耗尽后不再开始新文件夹。
    // 未上报的夹由调度侧按短间隔续跑，不算失败。
    let budget = crate::runtime::sync_budget_for(folder_total);
    // 同账户多文件夹共享一条已认证会话；任一夹出错即重连，避免坏会话污染。
    for (index, folder) in folders.iter().enumerate() {
        let remaining = budget.saturating_sub(started.elapsed());
        // 预算不够：不开始本夹（也不写失败报告）。首夹小余量作为硬中断兜底，
        // 避免极慢登录后以 0 超时白耗一次。
        if remaining < MIN_FOLDER_BUDGET || (index > 0 && remaining < FOLDER_SYNC_TIMEOUT) {
            break;
        }
        if crate::app_lock_blocks_background_work() {
            let mut dto = simple_folder_report(
                folder.id.to_string(),
                folder.name.clone(),
                0,
                0,
                Some("APP_LOCKED: sync cancelled".to_owned()),
            );
            dto.imap_reconciliation = Some(ImapReconciliationOutcome::Failed);
            reports.push(dto);
            break;
        }
        emit_stage_event(
            app.as_ref(),
            account_id,
            "folder",
            Some(&folder.name),
            Some(index + 1),
            Some(folder_total),
            Some(total_inserted),
        );
        // None → 默认 30 天；Some(0) → 不限天数（全量，重）；Some(n) → 近 n 天
        let effective_lookback = match lookback_days {
            None => Some(30),
            Some(0) => None,
            Some(days) => Some(days),
        };
        // Junk/Trash 本地仍空：强制 history_backfill，修复「游标已推到 uid_next 但 0 邮件」
        // （旧版例行跳过 junk 后偶发 EXAMINE 只写游标、或 lookback 未命中后再也拉不到）。
        let junk_or_trash = matches!(
            folder.special_use,
            Some(SpecialUse::Junk | SpecialUse::Trash)
        );
        let folder_id = folder.id;
        let folder_locally_empty = junk_or_trash
            && database
                .read(move |store| store.list_message_envelopes_by_folder(folder_id, 1, 0))
                .await
                .map_err(|e| e.to_string())?
                .is_empty();
        let folder_history_backfill = history_backfill || folder_locally_empty;
        let blob_dir = paths.blob_dir();
        let sync_request = ImapFolderSyncRequest {
            account_id,
            folder,
            auth: auth.clone(),
            batch_limit: SYNC_BATCH_LIMIT,
            initial_lookback_days: effective_lookback,
            history_backfill: folder_history_backfill,
            blob_dir: Some(blob_dir.as_path()),
            cancelled: Some(crate::runtime::cancelled),
        };
        // 单夹硬超时：慢夹/坏夹只记错误并继续，避免整账户被前端 180s 掐死。
        // 信封同步+FLAGS 对账在共享会话上一次完成（Junk/Trash 跳过对账拉取）。
        let skip_reconcile = junk_or_trash;
        let folder_result = tokio::time::timeout(FOLDER_SYNC_TIMEOUT.min(remaining), async {
            let database = crate::database::service().map_err(|e| e.to_string())?;
            shared_session
                .run_folder_cycle(database, &sync_request, !skip_reconcile)
                .await
                .map_err(|error| error.to_string())
        })
        .await;

        if folder_result.is_err() {
            shared_session.discard();
            if remaining < FOLDER_SYNC_TIMEOUT {
                // 首夹使用的是整任务最后余量，耗尽时交由调度器短延时续跑。
                break;
            }
        }
        match folder_result.unwrap_or_else(|_| {
            Err(format!(
                "文件夹同步超时（{}s），已跳过并继续其他文件夹",
                FOLDER_SYNC_TIMEOUT.as_secs()
            ))
        }) {
            Ok((report, reconcile)) => {
                let (mode, reconcile_error) = match reconcile {
                    Some(Ok(committed)) => {
                        let mode = match committed.verified_mode {
                            Some(VerifiedReconcileMode::Qresync) => {
                                ImapReconciliationOutcome::Qresync
                            }
                            Some(VerifiedReconcileMode::Full) => {
                                ImapReconciliationOutcome::VerifiedFull
                            }
                            None => ImapReconciliationOutcome::Legacy,
                        };
                        (mode, None)
                    }
                    Some(Err(error)) => {
                        (ImapReconciliationOutcome::Failed, Some(error.to_string()))
                    }
                    None => (ImapReconciliationOutcome::Skipped, None),
                };
                total_inserted += report.inserted;
                folders_synced += 1;
                let phase = if skip_reconcile {
                    "folder_done"
                } else {
                    "reconcile"
                };
                emit_stage_event(
                    app.as_ref(),
                    account_id,
                    phase,
                    Some(&folder.name),
                    Some(index + 1),
                    Some(folder_total),
                    Some(total_inserted),
                );
                let mut dto = simple_folder_report(
                    folder.id.to_string(),
                    folder.name.clone(),
                    report.inserted,
                    report.skipped_existing,
                    reconcile_error,
                );
                dto.uidvalidity_reset = report.uidvalidity_reset;
                dto.imap_reconciliation = Some(mode);
                reports.push(dto);
            }
            Err(error) => {
                let mut dto = simple_folder_report(
                    folder.id.to_string(),
                    folder.name.clone(),
                    0,
                    0,
                    Some(error),
                );
                dto.imap_reconciliation = Some(ImapReconciliationOutcome::Failed);
                reports.push(dto);
            }
        }
    }

    shared_session.close().await;
    emit_stage_event(
        app.as_ref(),
        account_id,
        "done",
        None,
        Some(folder_total),
        Some(folder_total),
        Some(total_inserted),
    );
    Ok(AccountSyncReportDto {
        account_id: account_id.to_string(),
        folders_synced,
        total_inserted,
        folders: reports,
    })
}

pub(crate) fn validate_remote_folder_scope(
    store: &MailboxStore,
    account: &Account,
    requested_ids: &[Uuid],
) -> Result<(), String> {
    if !matches!(
        account.protocol,
        ProtocolKind::ImapSmtp | ProtocolKind::Exchange
    ) || requested_ids.is_empty()
    {
        return Ok(());
    }
    let local_metadata = store
        .list_folder_local_metadata(account.id)
        .map_err(|error| error.to_string())?;
    if requested_ids
        .iter()
        .any(|id| local_metadata.get(id).is_some_and(|meta| meta.local_only))
    {
        return Err("SYNC_LOCAL_FOLDER_ONLY: 本地专用目录不支持远端同步".to_owned());
    }
    Ok(())
}

pub(super) fn emit_stage_event(
    app: Option<&AppHost>,
    account_id: Uuid,
    phase: &str,
    folder_name: Option<&str>,
    folder_index: Option<usize>,
    folder_total: Option<usize>,
    inserted_so_far: Option<usize>,
) {
    emit_sync_progress(
        app,
        SyncProgressEventDto {
            run_id: None,
            account_id: account_id.to_string(),
            phase: phase.to_owned(),
            folder_name: folder_name.map(str::to_owned),
            folder_index,
            folder_total,
            inserted_so_far,
        },
    );
}

pub(super) fn simple_folder_report(
    folder_id: String,
    name: String,
    inserted: usize,
    skipped_existing: usize,
    error: Option<String>,
) -> FolderSyncReportDto {
    FolderSyncReportDto {
        folder_id,
        name,
        inserted,
        skipped_existing,
        uidvalidity_reset: false,
        error,
        imap_reconciliation: None,
    }
}

pub(super) async fn load_sync_setup(
    db: &mailbox_storage::DbService,
    account: &Account,
) -> Result<
    (
        AccountServerConfig,
        Option<ProxyTunnelTarget>,
        Option<String>,
        ResolvedImapCredentials,
    ),
    String,
> {
    let (aid, setup_acct, cred_acct) = (account.id, account.clone(), account.clone());
    let (cfg, proxy, proxy_url) = db
        .write(move |store| {
            Ok((|| -> Result<_, String> {
                let cfg = load_or_infer_server_config(store, &setup_acct)?;
                let p_cfg = store.account_proxy_config(aid).map_err(|e| e.to_string())?;
                let pw = AppSecretStore
                    .get_secret(&CredentialTarget::new(aid, CredentialKind::ProxyPassword))
                    .ok()
                    .flatten();
                let url = p_cfg
                    .as_ref()
                    .and_then(|p| (!p.host.trim().is_empty()).then(|| p.proxy_url(pw.as_deref())));
                let proxy = p_cfg
                    .as_ref()
                    .and_then(|p| ProxyTunnelTarget::from_account_proxy(p, pw));
                Ok((cfg, proxy, url))
            })())
        })
        .await
        .map_err(|e| e.to_string())??;
    let creds =
        tokio::task::spawn_blocking(move || resolve_imap_credentials_fresh(aid, &cred_acct))
            .await
            .map_err(|_| "CREDENTIAL_WORKER_FAILED".to_owned())??;
    Ok((cfg, proxy, proxy_url, creds))
}
