use super::*;
use mailbox_backends::jmap::jmap_message_id;

/// 同步 JMAP mailbox 列表到本地文件夹。
///
/// `Mailbox/get` 取回全部 mailbox，按确定性 UUID 派生本地 `FolderId` 并 upsert。
///
/// # Errors
///
/// 当网络拉取或本地 upsert 失败时返回错误。
pub async fn sync_jmap_mailboxes(
    store: &MailboxStore,
    source: &dyn JmapSource,
    account_id: AccountId,
) -> AppResult<JmapMailboxSyncReport> {
    let mailboxes = source.list_mailboxes().await?;
    let mut folders = Vec::with_capacity(mailboxes.len());
    for mailbox in &mailboxes {
        let folder = jmap_mailbox_to_folder(account_id, mailbox);
        folders.push(store.upsert_remote_folder(&folder)?);
    }
    Ok(JmapMailboxSyncReport { folders })
}

/// 全量同步单个 mailbox 的邮件信封。
///
/// 流程：`Email/query` 分页取 id → `Email/get` 取元数据 → 与 email id 映射一起
/// 入库（每页一个事务，未提供 state 故不前移游标）。全部分页完成后再以
/// `email_state()` 捕获的对象 state 持久化游标，保证「游标已前移但邮件未入库」
/// 不会发生。
///
/// # Errors
///
/// 当分页参数溢出、网络拉取或本地事务提交失败时返回错误。
pub async fn sync_jmap_folder_emails(
    store: &MailboxStore,
    source: &dyn JmapSource,
    request: &JmapFolderSyncRequest<'_>,
) -> AppResult<JmapEmailSyncReport> {
    let limit = request.query_limit.clamp(1, DEFAULT_JMAP_QUERY_LIMIT);
    let folder_id = jmap_folder_id(request.account_id, &request.mailbox.id);
    let mut inserted = 0;
    let mut skipped_existing = 0;
    let mut position = 0u32;
    loop {
        let ids = source
            .query_email_ids(&request.mailbox.id, position, limit)
            .await?;
        if ids.is_empty() {
            break;
        }
        let fetched = u32::try_from(ids.len())
            .map_err(|error| AppError::validation("JMAP_QUERY_PAGE_OVERFLOW", error.to_string()))?;
        let emails = source.get_emails(&ids).await?;
        let references: Vec<_> = emails
            .iter()
            .filter_map(|email| {
                email
                    .references_header()
                    .map(|refs| (jmap_message_id(request.account_id, &email.id), refs))
            })
            .collect();
        let (rows, skipped) = jmap_rows_for_refresh(store, request.account_id, folder_id, emails)?;
        skipped_existing += skipped;
        inserted += rows.len().saturating_sub(skipped);
        // 各页仅落信封 + 映射，state 留空（COALESCE 保留既有游标），完成后再前移。
        store.commit_jmap_envelope_batch_with_references(
            &pending_state(request.account_id),
            &rows,
            &references,
        )?;
        if fetched < limit {
            break;
        }
        position = position.checked_add(fetched).ok_or_else(|| {
            AppError::validation("JMAP_QUERY_POSITION_OVERFLOW", "position overflow")
        })?;
    }
    let email_state = source.email_state().await?;
    store.upsert_jmap_account_state(&JmapAccountState {
        account_id: request.account_id,
        mailbox_state: None,
        email_state: Some(email_state.clone()),
        error_json: None,
    })?;
    Ok(JmapEmailSyncReport {
        inserted,
        skipped_existing,
        email_state,
    })
}

/// 基于持久化的 `Email` state 执行增量同步。
///
/// `Email/changes` 取回 created/updated/destroyed：created 拉取并入库，
/// updated 回放标志，destroyed 删除本地缓存，最后原子前移 state。
/// 服务端返回 `cannotCalculateChanges` 时不前移 state，返回标志由调用方决定
/// 是否对相关 mailbox 执行 `sync_jmap_folder_emails` 全量重建。
///
/// 读模型 MVP 限制：`updated` 仅回放 seen/flagged 标志，不应用服务端文件夹移动
/// （`messages.folder_id` 由后续全量同步纠正）。
///
/// # Errors
///
/// 当尚无持久化 state、网络拉取或本地写入失败时返回错误。
pub async fn sync_jmap_email_changes(
    store: &MailboxStore,
    source: &dyn JmapSource,
    account_id: AccountId,
) -> AppResult<JmapChangesReport> {
    let since = store
        .jmap_account_state(account_id)?
        .and_then(|state| state.email_state)
        .ok_or_else(|| {
            AppError::validation(
                "JMAP_EMAIL_STATE_MISSING",
                "jmap email state is missing; run full sync before incremental changes",
            )
        })?;
    let changes = source.email_changes(&since).await?;
    if changes.cannot_calculate_changes {
        return Ok(JmapChangesReport {
            created: 0,
            updated: 0,
            destroyed: 0,
            new_state: String::new(),
            cannot_calculate_changes: true,
        });
    }

    // destroyed：按 email id 反查本地消息并删除。
    let mut destroyed = 0;
    for email_id in &changes.destroyed {
        if let Some(message_id) = store.message_id_by_jmap_email(account_id, email_id)? {
            store.delete_message(message_id)?;
            destroyed += 1;
        }
    }

    // created + updated：批量取元数据，按是否已存在分别处理。
    let to_fetch: Vec<String> = changes
        .created
        .iter()
        .chain(changes.updated.iter())
        .cloned()
        .collect();
    let emails = if to_fetch.is_empty() {
        Vec::new()
    } else {
        source.get_emails(&to_fetch).await?
    };
    let mut new_rows = Vec::new();
    let references: Vec<_> = emails
        .iter()
        .filter_map(|email| {
            email
                .references_header()
                .map(|refs| (jmap_message_id(account_id, &email.id), refs))
        })
        .collect();
    let mut updated = 0;
    let mut created = 0;
    for email in &emails {
        let Some(mailbox_id) = email.mailbox_ids.first() else {
            continue;
        };
        let folder_id = jmap_folder_id(account_id, mailbox_id);
        let mut envelope = jmap_email_to_envelope(account_id, folder_id, email);
        if store
            .message_id_by_jmap_email(account_id, &email.id)?
            .is_some()
        {
            store.update_message_flags(envelope.id, Some(envelope.seen), Some(envelope.flagged))?;
            envelope.folder_id = store.message_envelope(envelope.id)?.folder_id;
            updated += 1;
        } else {
            created += 1;
        }
        let mapping = JmapMessageMapping {
            account_id,
            folder_id: envelope.folder_id,
            message_id: envelope.id,
            email_id: email.id.clone(),
        };
        new_rows.push((envelope, mapping));
    }

    // 原子提交新邮件 + 前移 email state。
    store.commit_jmap_envelope_batch_with_references(
        &JmapAccountState {
            account_id,
            mailbox_state: None,
            email_state: Some(changes.new_state.clone()),
            error_json: None,
        },
        &new_rows,
        &references,
    )?;
    Ok(JmapChangesReport {
        created,
        updated,
        destroyed,
        new_state: changes.new_state,
        cannot_calculate_changes: false,
    })
}
