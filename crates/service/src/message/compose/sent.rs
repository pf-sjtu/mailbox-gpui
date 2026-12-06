use super::*;

pub(crate) fn compose_request_fingerprint(draft: &OutboundMessage) -> Result<String, String> {
    use sha2::{Digest, Sha256};

    struct HashWriter(Sha256);
    impl std::io::Write for HashWriter {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.update(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut writer = HashWriter(Sha256::new());
    writer.0.update(b"mailbox-compose-request-v1");
    serde_json::to_writer(&mut writer, draft).map_err(|error| error.to_string())?;
    let mut hex = String::with_capacity(64);
    for byte in writer.0.finalize() {
        use std::fmt::Write;
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}

pub(crate) fn reserve_compose_attempt(
    store: &MailboxStore,
    paths: &AppPaths,
    draft: &OutboundMessage,
    account_id: Uuid,
    draft_id: Option<Uuid>,
    attempt_id: Uuid,
    message_id: &str,
    fingerprint: &str,
    source_body_ref: Option<&str>,
    acknowledge_receipt: bool,
) -> Result<Option<mailbox_storage::ComposeRecoveryReceipt>, String> {
    if let Some(receipt) = store
        .find_duplicate_compose_attempt(account_id, fingerprint)
        .map_err(|error| error.to_string())?
    {
        return Ok(Some(receipt));
    }
    reserve_compose_snapshot(store, paths, draft, attempt_id, |reference| {
        store.begin_recoverable_compose_attempt(
            attempt_id,
            account_id,
            draft_id,
            message_id,
            fingerprint,
            Some(reference),
            source_body_ref,
            acknowledge_receipt,
        )
    })
}

pub(crate) fn reserve_claimed_scheduled_attempt(
    store: &MailboxStore,
    paths: &AppPaths,
    draft: &OutboundMessage,
    scheduled: &ScheduledSend,
    attempt_id: Uuid,
    message_id: &str,
    source_body_ref: Option<&str>,
) -> Result<Option<mailbox_storage::ComposeRecoveryReceipt>, String> {
    reserve_compose_snapshot(store, paths, draft, attempt_id, |reference| {
        store.begin_claimed_scheduled_send_attempt(
            scheduled,
            attempt_id,
            message_id,
            Some(reference),
            source_body_ref,
        )
    })
}

fn reserve_compose_snapshot(
    store: &MailboxStore,
    paths: &AppPaths,
    draft: &OutboundMessage,
    attempt_id: Uuid,
    reserve: impl FnOnce(&str) -> AppResult<Option<mailbox_storage::ComposeRecoveryReceipt>>,
) -> Result<Option<mailbox_storage::ComposeRecoveryReceipt>, String> {
    let blobs = BlobStore::open_app_blobs(paths).map_err(|error| error.to_string())?;
    let snapshot = serde_json::to_vec(draft).map_err(|error| error.to_string())?;
    let reference = blobs
        .put_message_body(attempt_id, &snapshot)
        .map_err(|error| error.to_string())?;
    let result = {
        let _guard = blobs
            .acquire_inflight_guard(&reference)
            .map_err(|error| error.to_string())?;
        reserve(&reference)
    };
    if !matches!(&result, Ok(None))
        && let Ok(orphans) = store.filter_orphaned_blob_refs(&[reference])
    {
        let _ = blobs.delete_refs(&orphans);
    }
    result.map_err(|error| error.to_string())
}

pub(crate) fn settle_compose_attempt(
    store: &MailboxStore,
    attempt_id: Uuid,
    outcome: Result<String, String>,
) -> Result<String, String> {
    match outcome {
        Ok(message_id) => {
            store.finish_compose_attempt(attempt_id, Some(&message_id), None)
                .map_err(|_| format!(
                    "COMPOSE_OUTCOME_UNKNOWN: 服务端已接受邮件 {message_id}，本地确认记录写入失败。请先核对发送记录。"
                ))?;
            Ok(message_id)
        }
        Err(error) => {
            let unknown =
                error.contains("SMTP_SEND_UNKNOWN") || error.contains("COMPOSE_OUTCOME_UNKNOWN");
            let recorded = store.finish_compose_attempt(attempt_id, None, Some((&error, unknown)));
            if unknown || recorded.is_err() {
                Err(format!(
                    "COMPOSE_OUTCOME_UNKNOWN: 发送结果待核验，请先检查已发送邮件。{error}"
                ))
            } else {
                Err(error)
            }
        }
    }
}

pub(crate) fn finalize_accepted_compose(
    store: &MailboxStore,
    paths: &AppPaths,
    config: &AppConfig,
    account: &Account,
    draft: &OutboundMessage,
    existing_draft_id: Option<Uuid>,
    attempt_id: Uuid,
    message_id: &str,
    source_body_ref: Option<&str>,
    clean_up_draft: bool,
) -> (Option<Uuid>, Option<String>) {
    let mut failures = Vec::new();
    // Exchange 发送时已经在服务端保存副本。
    let saved_id = if account.protocol == ProtocolKind::Exchange {
        None
    } else {
        match save_sent_copy(store, paths, account, draft, Some(message_id), attempt_id) {
            Ok(id) => id,
            Err(error) => {
                eprintln!("[compose-send] sent copy failed message={message_id}: {error}");
                failures.push("COMPOSE_SENT_COPY_FAILED");
                None
            }
        }
    };
    if account.protocol != ProtocolKind::Exchange && saved_id.is_none() && failures.is_empty() {
        failures.push("COMPOSE_SENT_FOLDER_MISSING");
    }
    if failures.is_empty()
        && let (Some(draft_id), Some(expected)) = (existing_draft_id, source_body_ref)
        && store.message_body_ref(draft_id).ok().flatten().as_deref() == Some(expected)
    {
        if clean_up_draft {
            if let Err(error) = discard_draft_after_send(store, config, account.id, draft_id) {
                eprintln!("[compose-send] discard draft failed draft={draft_id}: {error}");
                failures.push("COMPOSE_DRAFT_CLEANUP_PENDING");
            }
        } else {
            // 恢复发生在原撰写生命周期外，保留可能正在编辑的草稿。
            failures.push("COMPOSE_DRAFT_CLEANUP_PENDING");
        }
    }
    let mut local_error = (!failures.is_empty()).then(|| failures.join(", "));
    if let Err(error) = store.record_compose_local_repairs(attempt_id, local_error.as_deref()) {
        eprintln!("[compose-send] failed to record local repairs attempt={attempt_id}: {error}");
        local_error.get_or_insert_with(|| "COMPOSE_LOCAL_REPAIR_LOG_FAILED".to_owned());
    }
    release_compose_snapshot_if_finished(store, paths, attempt_id);
    (saved_id, local_error)
}

pub(crate) fn release_compose_snapshot_if_finished(
    store: &MailboxStore,
    paths: &AppPaths,
    attempt_id: Uuid,
) {
    if let Ok(Some(reference)) = store.release_compose_recovery_snapshot(attempt_id)
        && let Ok(orphans) = store.filter_orphaned_blob_refs(&[reference])
        && let Ok(blobs) = BlobStore::open_app_blobs(paths)
    {
        let _ = blobs.delete_refs(&orphans);
    }
}

pub(crate) fn repair_accepted_compose_attempts(
    store: &MailboxStore,
    paths: &AppPaths,
    config: &AppConfig,
) -> Result<(), String> {
    for receipt in store
        .list_compose_repairs(8)
        .map_err(|error| error.to_string())?
    {
        if crate::app_lock_blocks_background_work() {
            break;
        }
        if let Err(error) = repair_accepted_compose_attempt(store, paths, config, &receipt) {
            eprintln!("[compose-repair] attempt={} error={error}", receipt.id);
            store
                .record_compose_local_repairs(
                    receipt.id,
                    Some("COMPOSE_REPAIR_SNAPSHOT_UNAVAILABLE"),
                )
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

pub(crate) fn repair_accepted_compose_attempt(
    store: &MailboxStore,
    paths: &AppPaths,
    config: &AppConfig,
    receipt: &mailbox_storage::ComposeRecoveryReceipt,
) -> Result<(), String> {
    let account = store
        .account_by_id(receipt.account_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "COMPOSE_ACCOUNT_MISSING".to_owned())?;
    let reference = receipt
        .snapshot_ref
        .as_deref()
        .ok_or_else(|| "COMPOSE_REPAIR_SNAPSHOT_MISSING".to_owned())?;
    let blobs = BlobStore::open_app_blobs(paths).map_err(|error| error.to_string())?;
    let snapshot = blobs.read(reference).map_err(|error| error.to_string())?;
    let draft = serde_json::from_slice(&snapshot).map_err(|error| error.to_string())?;
    finalize_accepted_compose(
        store,
        paths,
        config,
        &account,
        &draft,
        receipt.draft_id,
        receipt.id,
        &receipt.remote_message_id,
        receipt.source_body_ref.as_deref(),
        false,
    );
    Ok(())
}

#[cfg(test)]
pub(crate) fn save_sent_copy_if_possible(
    store: &MailboxStore,
    paths: &AppPaths,
    account: &Account,
    draft: &OutboundMessage,
    rfc_message_id: Option<&str>,
) -> Result<Option<Uuid>, String> {
    save_sent_copy(store, paths, account, draft, rfc_message_id, Uuid::new_v4())
}

fn save_sent_copy(
    store: &MailboxStore,
    paths: &AppPaths,
    account: &Account,
    draft: &OutboundMessage,
    rfc_message_id: Option<&str>,
    local_message_id: Uuid,
) -> Result<Option<Uuid>, String> {
    if let Ok(existing) = store.message_envelope(local_message_id)
        && existing.account_id == account.id
    {
        return Ok(Some(local_message_id));
    }
    let Some(sent_folder) = store
        .list_folders(account.id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|folder| folder.special_use == Some(SpecialUse::Sent))
    else {
        return Ok(None);
    };
    if let Some(message_id) = rfc_message_id
        && let Some(existing) = store
            .sent_copy_by_rfc_id(account.id, sent_folder.id, message_id)
            .map_err(|error| error.to_string())?
    {
        return Ok(Some(existing));
    }
    let message = compose_envelope(
        local_message_id,
        account.id,
        sent_folder.id,
        draft,
        rfc_message_id,
    );
    let raw = match rfc_message_id {
        Some(message_id) => mailbox_backends::smtp::build_mime_message_with_id(draft, message_id)
            .map_err(|error| error.to_string())?,
        None => build_mime_message(draft).map_err(|error| error.to_string())?,
    };
    commit_outbound_snapshot(
        store,
        paths,
        &message,
        draft,
        SnapshotExpectation::New,
        &raw,
        None,
        None,
        None,
    )?;
    Ok(Some(local_message_id))
}

pub(crate) fn save_draft_copy_and_queue_sync(
    store: &MailboxStore,
    paths: &AppPaths,
    account: &Account,
    draft: &OutboundMessage,
    existing_draft_id: Option<Uuid>,
    compose_edit: Option<&ComposeEditDto>,
) -> Result<DraftSaveReceipt, String> {
    save_draft_snapshot(
        store,
        paths,
        account,
        draft,
        existing_draft_id,
        compose_edit,
        None,
    )
}

pub(crate) fn save_draft_snapshot(
    store: &MailboxStore,
    paths: &AppPaths,
    account: &Account,
    draft: &OutboundMessage,
    existing_draft_id: Option<Uuid>,
    compose_edit: Option<&ComposeEditDto>,
    scheduled: Option<(Uuid, i64)>,
) -> Result<DraftSaveReceipt, String> {
    save_draft_snapshot_checked(
        store,
        paths,
        account,
        draft,
        existing_draft_id,
        compose_edit,
        scheduled,
        None,
    )
}

pub(crate) fn save_draft_snapshot_checked(
    store: &MailboxStore,
    paths: &AppPaths,
    account: &Account,
    draft: &OutboundMessage,
    existing_draft_id: Option<Uuid>,
    compose_edit: Option<&ComposeEditDto>,
    scheduled: Option<(Uuid, i64)>,
    required_body_ref: Option<&str>,
) -> Result<DraftSaveReceipt, String> {
    let drafts_folder = store
        .list_folders(account.id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|folder| folder.special_use == Some(SpecialUse::Drafts))
        .ok_or_else(|| format!("drafts folder missing for account {}", account.email))?;
    let schedule_source = existing_draft_id.filter(|_| scheduled.is_some());
    let (draft_message_id, reuse) = resolve_reusable_draft_id(
        store,
        account.id,
        drafts_folder.id,
        existing_draft_id.filter(|_| scheduled.is_none()),
    );
    let expected_body_ref = reuse
        .then(|| store.message_body_ref(draft_message_id))
        .transpose()
        .map_err(|error| error.to_string())?;
    if let Some(required) = required_body_ref
        && expected_body_ref.as_ref().and_then(Option::as_deref) != Some(required)
    {
        return Err("DRAFT_CHANGED".to_owned());
    }
    let preserved_ews_item_id = reuse
        .then(|| {
            draft_snapshot_ews_item_id(store, paths, draft_message_id)
                .ok()
                .flatten()
        })
        .flatten();
    let preserved_imap_uid = reuse
        .then(|| {
            draft_replace_imap_uid(store, paths, account.id, drafts_folder.id, draft_message_id)
        })
        .flatten()
        .map(|mapping| (mapping.uid, mapping.uid_validity));
    let preserved_smtp_message_id = reuse
        .then(|| {
            draft_snapshot_smtp_message_id(store, paths, draft_message_id)
                .ok()
                .flatten()
        })
        .flatten();
    let append_unconfirmed =
        reuse && draft_snapshot_append_unconfirmed(store, paths, draft_message_id).unwrap_or(false);
    let snapshot = draft_snapshot_json(
        draft,
        preserved_ews_item_id.as_deref(),
        preserved_imap_uid,
        preserved_smtp_message_id.as_deref(),
        append_unconfirmed,
        compose_edit,
    )
    .map_err(|error| error.to_string())?;
    let config = AppConfig::load_from_paths(paths).map_err(|error| error.to_string())?;
    let append = if !append_unconfirmed && should_enqueue_message_server_ops(account, &config) {
        Some(build_message_operation(
            account.id,
            OutboxOperationKind::AppendDraft,
            &serde_json::json!({"message_id": draft_message_id, "folder_id": drafts_folder.id}),
        )?)
    } else {
        None
    };
    let scheduled = scheduled.map(|(id, scheduled_at_epoch_secs)| ScheduledSend {
        id,
        account_id: account.id,
        draft_message_id,
        scheduled_at_epoch_secs,
        status: ScheduledSendStatus::Pending,
        remote_message_id: None,
        last_error: None,
    });
    let message = compose_envelope(draft_message_id, account.id, drafts_folder.id, draft, None);
    let queued_sync_operation_id = commit_outbound_snapshot(
        store,
        paths,
        &message,
        draft,
        expected_body_ref
            .as_ref()
            .map_or(SnapshotExpectation::New, |body| {
                SnapshotExpectation::Existing(body.as_deref())
            }),
        snapshot.as_bytes(),
        append.as_ref(),
        scheduled.as_ref(),
        schedule_source,
    )?;
    if queued_sync_operation_id.is_some() {
        crate::outbox_worker::wake_outbox_worker();
    }
    Ok(DraftSaveReceipt {
        draft_message_id,
        queued_sync_operation_id,
    })
}

/// 保留新建、已有空引用、已有具体引用三个条件快照状态。
#[derive(Clone, Copy)]
enum SnapshotExpectation<'a> {
    New,
    Existing(Option<&'a str>),
}

fn commit_outbound_snapshot(
    store: &MailboxStore,
    paths: &AppPaths,
    message: &mailbox_core::MessageEnvelope,
    draft: &OutboundMessage,
    expected_body_ref: SnapshotExpectation<'_>,
    raw: &[u8],
    append: Option<&OutboxOperation>,
    scheduled: Option<&ScheduledSend>,
    schedule_source_draft_id: Option<Uuid>,
) -> Result<Option<Uuid>, String> {
    use mailbox_storage::{AttachmentMetadata, SearchDocument};

    let blobs = BlobStore::open_app_blobs(paths).map_err(|error| error.to_string())?;
    let mut refs = Vec::with_capacity(1 + draft.attachments.len());
    let result = (|| {
        let body_ref = blobs
            .put_message_body(Uuid::new_v4(), raw)
            .map_err(|error| error.to_string())?;
        refs.push(body_ref.clone());
        let mut guards = vec![
            blobs
                .acquire_inflight_guard(&body_ref)
                .map_err(|error| error.to_string())?,
        ];
        let mut attachments = Vec::with_capacity(draft.attachments.len());
        for attachment in &draft.attachments {
            let blob_ref = blobs
                .put_attachment(Uuid::new_v4(), &attachment.filename, &attachment.content)
                .map_err(|error| error.to_string())?;
            refs.push(blob_ref.clone());
            guards.push(
                blobs
                    .acquire_inflight_guard(&blob_ref)
                    .map_err(|error| error.to_string())?,
            );
            attachments.push((
                AttachmentMetadata {
                    filename: attachment.filename.clone(),
                    mime_type: attachment.mime_type.clone(),
                    blob_ref,
                },
                attachment.content.len() as u64,
            ));
        }
        store
            .commit_compose_snapshot(
                message,
                match expected_body_ref {
                    SnapshotExpectation::New => None,
                    SnapshotExpectation::Existing(body) => Some(body),
                },
                &body_ref,
                &attachments,
                &SearchDocument {
                    message_id: message.id,
                    sender: &draft.from.address,
                    recipients: &recipient_index_text(draft),
                    subject: &draft.subject,
                    body: &draft.text_body,
                    attachment_name: &attachment_index_text(draft),
                },
                append,
                scheduled,
                schedule_source_draft_id,
            )
            .map_err(|error| error.to_string())
    })();
    // 提交失败时只回收本次准备的版本；提交成功时再清理旧版本。
    let candidates = match &result {
        Ok((stale, _)) => stale,
        Err(_) => &refs,
    };
    if let Ok(orphans) = store.filter_orphaned_blob_refs(candidates) {
        let _ = blobs.delete_refs(&orphans);
    }
    result.map(|(_, queued)| queued)
}

fn compose_envelope(
    id: Uuid,
    account_id: Uuid,
    folder_id: Uuid,
    draft: &OutboundMessage,
    rfc_message_id: Option<&str>,
) -> mailbox_core::MessageEnvelope {
    mailbox_core::MessageEnvelope {
        id,
        account_id,
        folder_id,
        from: draft.from.clone(),
        subject: draft.subject.clone(),
        snippet: sent_snippet(&draft.text_body),
        seen: true,
        flagged: false,
        pinned: false,
        has_attachment: !draft.attachments.is_empty(),
        date_epoch: None,
        thread_id: None,
        rfc_message_id: rfc_message_id.map(str::to_owned),
        in_reply_to: None,
        snoozed_until_epoch: None,
        category_bucket: None,
        sub_kind: None,
        extracted_code: None,
        is_vip: false,
    }
}
