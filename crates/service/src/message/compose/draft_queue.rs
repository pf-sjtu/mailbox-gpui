use super::*;

pub(crate) fn schedule_draft_send(
    store: &MailboxStore,
    paths: &AppPaths,
    account: &Account,
    draft: &OutboundMessage,
    scheduled_at_epoch_secs: i64,
    now_epoch_secs: i64,
    compose_edit: Option<&ComposeEditDto>,
    source_draft_id: Option<Uuid>,
) -> Result<ScheduleDraftSendReceipt, AppError> {
    if scheduled_at_epoch_secs <= now_epoch_secs {
        return Err(AppError::validation(
            "SCHEDULED_SEND_IN_PAST",
            "scheduled send time must be in the future",
        ));
    }
    let scheduled_send_id = Uuid::new_v4();
    let draft_receipt = save_draft_snapshot(
        store,
        paths,
        account,
        draft,
        source_draft_id,
        compose_edit,
        Some((scheduled_send_id, scheduled_at_epoch_secs)),
    )
    .map_err(|message| AppError::Internal {
        code: "SCHEDULED_SEND_SAVE_FAILED".to_owned(),
        message,
        retryable: false,
    })?;
    crate::outbox_worker::wake_scheduled_worker();
    Ok(ScheduleDraftSendReceipt {
        scheduled_send_id,
        draft_message_id: draft_receipt.draft_message_id,
    })
}

/// 发送成功后丢掉本地草稿：必须同账户且仍在 Drafts，避免误删已移动的邮件。
pub(crate) fn discard_draft_after_send(
    store: &MailboxStore,
    config: &AppConfig,
    account_id: Uuid,
    draft_message_id: Uuid,
) -> Result<(), String> {
    let envelope = store
        .message_envelope(draft_message_id)
        .map_err(|error| error.to_string())?;
    if envelope.account_id != account_id {
        return Err("draft does not belong to the sending account".to_owned());
    }
    let drafts_id = store
        .list_folders(account_id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|folder| folder.special_use == Some(SpecialUse::Drafts))
        .map(|folder| folder.id);
    if drafts_id != Some(envelope.folder_id) {
        return Ok(());
    }
    execute_message_batch_item(
        store,
        config,
        &mut crate::BatchResolveCache::default(),
        draft_message_id,
        &MessageBatchActionDto::Delete,
    )?;
    Ok(())
}

pub(crate) fn record_draft_ews_item_id(
    store: &MailboxStore,
    paths: &AppPaths,
    draft_message_id: Uuid,
    ews_item_id: &str,
) -> Result<(), String> {
    patch_draft_snapshot_json(store, paths, draft_message_id, |snapshot| {
        snapshot["ews_item_id"] = serde_json::Value::String(ews_item_id.to_owned());
    })
}

pub(crate) fn record_draft_imap_uid(
    store: &MailboxStore,
    paths: &AppPaths,
    draft_message_id: Uuid,
    uid: u32,
    uid_validity: u64,
) -> Result<(), String> {
    patch_draft_snapshot_json(store, paths, draft_message_id, |snapshot| {
        snapshot["imap_uid"] = serde_json::json!(uid);
        snapshot["imap_uid_validity"] = serde_json::json!(uid_validity);
        snapshot["imap_append_unconfirmed"] = serde_json::json!(false);
    })
}

pub(crate) fn record_draft_append_unconfirmed(
    store: &MailboxStore,
    paths: &AppPaths,
    draft_message_id: Uuid,
) -> Result<(), String> {
    patch_draft_snapshot_json(store, paths, draft_message_id, |snapshot| {
        snapshot["imap_append_unconfirmed"] = serde_json::json!(true);
    })
}

#[cfg(test)]
pub(crate) fn record_draft_smtp_message_id(
    store: &MailboxStore,
    paths: &AppPaths,
    draft_message_id: Uuid,
    smtp_message_id: &str,
) -> Result<(), String> {
    patch_draft_snapshot_json(store, paths, draft_message_id, |snapshot| {
        snapshot["smtp_message_id"] = serde_json::Value::String(smtp_message_id.to_owned());
    })
}

/// 同一草稿多次发送/超时重试必须复用 Message-ID，避免被对端当成两封信。
#[cfg(test)]
pub(crate) fn rfc822_message_id_for_compose(
    store: &MailboxStore,
    paths: &AppPaths,
    draft_message_id: Option<Uuid>,
) -> String {
    if let Some(draft_id) = draft_message_id {
        if let Ok(Some(existing)) = draft_snapshot_smtp_message_id(store, paths, draft_id) {
            return existing;
        }
        let generated = mailbox_backends::generate_rfc822_message_id();
        let _ = record_draft_smtp_message_id(store, paths, draft_id, &generated);
        return generated;
    }
    mailbox_backends::generate_rfc822_message_id()
}

pub(crate) fn draft_replace_imap_uid(
    store: &MailboxStore,
    paths: &AppPaths,
    account_id: Uuid,
    folder_id: Uuid,
    message_id: Uuid,
) -> Option<mailbox_core::ImapMessageUid> {
    if let Ok(Some(mapping)) = store.imap_uid_by_message_id(message_id)
        && mapping.uid > 0
        && mapping.uid_validity > 0
    {
        return Some(mapping);
    }
    let (uid, uid_validity) = draft_snapshot_imap_uid(store, paths, message_id)
        .ok()
        .flatten()?;
    Some(mailbox_core::ImapMessageUid {
        account_id,
        folder_id,
        message_id,
        uid_validity,
        uid,
    })
}

/// 写入 `imap_message_uids`；草稿路径同时写入 snapshot 作为表映射丢失时的后备。
/// 表或 snapshot 任一成功即视为可恢复，避免 APPEND 成功后再重试造出第二份远端草稿。
pub(crate) fn persist_imap_uid_mapping(
    store: &MailboxStore,
    mapping: &mailbox_core::ImapMessageUid,
    snapshot_paths: Option<&AppPaths>,
) -> Result<(), String> {
    let table_err = store
        .upsert_imap_message_uid(mapping)
        .err()
        .map(|error| error.to_string());
    if let Some(paths) = snapshot_paths {
        let snap_err = record_draft_imap_uid(
            store,
            paths,
            mapping.message_id,
            mapping.uid,
            mapping.uid_validity,
        )
        .err();
        if table_err.is_none() || snap_err.is_none() {
            return Ok(());
        }
        return Err(format!(
            "imap uid table: {}; snapshot: {}",
            table_err.unwrap_or_default(),
            snap_err.unwrap_or_default()
        ));
    }
    table_err.map_or(Ok(()), Err)
}
