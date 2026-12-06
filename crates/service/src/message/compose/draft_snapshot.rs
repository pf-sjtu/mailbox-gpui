use super::*;

pub(crate) fn resolve_reusable_draft_id(
    store: &MailboxStore,
    account_id: Uuid,
    drafts_folder_id: Uuid,
    existing_draft_id: Option<Uuid>,
) -> (Uuid, bool) {
    let Some(existing) = existing_draft_id else {
        return (Uuid::new_v4(), false);
    };
    match store.message_envelope(existing) {
        Ok(envelope)
            if envelope.account_id == account_id && envelope.folder_id == drafts_folder_id =>
        {
            (existing, true)
        }
        _ => (Uuid::new_v4(), false),
    }
}

pub(crate) fn draft_snapshot_json(
    draft: &OutboundMessage,
    ews_item_id: Option<&str>,
    imap_uid: Option<(u32, u64)>,
    smtp_message_id: Option<&str>,
    imap_append_unconfirmed: bool,
    compose_edit: Option<&ComposeEditDto>,
) -> Result<String, serde_json::Error> {
    serde_json::to_string(&json!({
        "from": draft.from,
        "to": draft.to,
        "cc": draft.cc,
        "bcc": draft.bcc,
        "subject": draft.subject,
        "text_body": draft.text_body,
        "html_body": draft.html_body,
        "request_read_receipt": draft.request_read_receipt,
        "extra_headers": draft.extra_headers,
        "ews_item_id": ews_item_id,
        "imap_uid": imap_uid.map(|(uid, _)| uid),
        "imap_uid_validity": imap_uid.map(|(_, validity)| validity),
        "smtp_message_id": smtp_message_id,
        "imap_append_unconfirmed": imap_append_unconfirmed,
        "compose_edit": compose_edit,
        "attachments": draft.attachments.iter().map(|attachment| {
            json!({
                "filename": attachment.filename,
                "mime_type": attachment.mime_type,
                "size": attachment.content.len(),
            })
        }).collect::<Vec<_>>(),
    }))
}

#[derive(Debug, Deserialize)]
pub(crate) struct DraftSnapshot {
    pub(crate) from: EmailAddress,
    pub(crate) to: Vec<EmailAddress>,
    pub(crate) cc: Vec<EmailAddress>,
    pub(crate) bcc: Vec<EmailAddress>,
    pub(crate) subject: String,
    pub(crate) text_body: String,
    pub(crate) html_body: Option<String>,
    pub(crate) request_read_receipt: bool,
    #[serde(default)]
    pub(crate) extra_headers: Vec<(String, String)>,
    #[serde(default)]
    pub(crate) ews_item_id: Option<String>,
    #[serde(default)]
    pub(crate) imap_uid: Option<u32>,
    #[serde(default)]
    pub(crate) imap_uid_validity: Option<u64>,
    #[serde(default)]
    pub(crate) imap_append_unconfirmed: bool,
    #[serde(default)]
    pub(crate) smtp_message_id: Option<String>,
    #[serde(default)]
    pub(crate) compose_edit: Option<ComposeEditDto>,
    #[serde(default)]
    pub(crate) attachments: Vec<DraftSnapshotAttachment>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct DraftSnapshotAttachment {
    pub(crate) filename: String,
    pub(crate) mime_type: String,
    #[allow(dead_code)]
    pub(crate) size: usize,
}

/// 从本地草稿快照和附件 blob 重建出站邮件。
pub(crate) fn rebuild_outbound_from_draft(
    store: &MailboxStore,
    paths: &AppPaths,
    draft_message_id: Uuid,
) -> Result<OutboundMessage, String> {
    rebuild_outbound_with_editor(store, paths, draft_message_id).map(|(draft, _)| draft)
}

pub(crate) fn rebuild_outbound_with_editor(
    store: &MailboxStore,
    paths: &AppPaths,
    draft_message_id: Uuid,
) -> Result<(OutboundMessage, Option<ComposeEditDto>), String> {
    let body_ref = store
        .message_body_ref(draft_message_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("draft {draft_message_id} body is missing"))?;
    let blobs = BlobStore::open_app_blobs(paths).map_err(|error| error.to_string())?;
    let snapshot_bytes = blobs.read(&body_ref).map_err(|error| error.to_string())?;
    let snapshot: DraftSnapshot =
        serde_json::from_slice(&snapshot_bytes).map_err(|error| error.to_string())?;
    let attachments = store
        .list_message_attachments(draft_message_id)
        .map_err(|error| error.to_string())?;
    if attachments.len() != snapshot.attachments.len()
        || attachments
            .iter()
            .zip(&snapshot.attachments)
            .any(|(metadata, snapshot)| {
                metadata.filename != snapshot.filename || metadata.mime_type != snapshot.mime_type
            })
    {
        return Err(format!(
            "draft {draft_message_id} attachment metadata is incomplete or inconsistent"
        ));
    }
    let attachments = attachments
        .into_iter()
        .map(|metadata| {
            let content = blobs
                .read(&metadata.blob_ref)
                .map_err(|error| error.to_string())?;
            Ok(OutboundAttachment {
                filename: metadata.filename,
                mime_type: metadata.mime_type,
                content,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let draft = OutboundMessage {
        from: snapshot.from,
        to: snapshot.to,
        cc: snapshot.cc,
        bcc: snapshot.bcc,
        subject: snapshot.subject,
        text_body: snapshot.text_body,
        html_body: snapshot.html_body,
        attachments,
        request_read_receipt: snapshot.request_read_receipt,
        extra_headers: snapshot.extra_headers,
    };
    Ok((draft, snapshot.compose_edit))
}

pub(crate) fn draft_snapshot_ews_item_id(
    store: &MailboxStore,
    paths: &AppPaths,
    draft_message_id: Uuid,
) -> Result<Option<String>, String> {
    let body_ref = store
        .message_body_ref(draft_message_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("draft {draft_message_id} body is missing"))?;
    if let Some(item_id) = crate::ews_sync::ews_item_id_from_body_ref(&body_ref) {
        return Ok(Some(item_id.to_owned()));
    }
    let blobs = BlobStore::open_app_blobs(paths).map_err(|error| error.to_string())?;
    let snapshot_bytes = blobs.read(&body_ref).map_err(|error| error.to_string())?;
    let snapshot: DraftSnapshot =
        serde_json::from_slice(&snapshot_bytes).map_err(|error| error.to_string())?;
    Ok(snapshot.ews_item_id.filter(|id| !id.is_empty()))
}

pub(crate) fn draft_snapshot_smtp_message_id(
    store: &MailboxStore,
    paths: &AppPaths,
    draft_message_id: Uuid,
) -> Result<Option<String>, String> {
    let body_ref = store
        .message_body_ref(draft_message_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("draft {draft_message_id} body is missing"))?;
    let blobs = BlobStore::open_app_blobs(paths).map_err(|error| error.to_string())?;
    let snapshot_bytes = blobs.read(&body_ref).map_err(|error| error.to_string())?;
    let snapshot: DraftSnapshot =
        serde_json::from_slice(&snapshot_bytes).map_err(|error| error.to_string())?;
    Ok(snapshot
        .smtp_message_id
        .filter(|value| !value.trim().is_empty()))
}

pub(crate) fn draft_snapshot_imap_uid(
    store: &MailboxStore,
    paths: &AppPaths,
    draft_message_id: Uuid,
) -> Result<Option<(u32, u64)>, String> {
    let body_ref = store
        .message_body_ref(draft_message_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("draft {draft_message_id} body is missing"))?;
    let blobs = BlobStore::open_app_blobs(paths).map_err(|error| error.to_string())?;
    let snapshot_bytes = blobs.read(&body_ref).map_err(|error| error.to_string())?;
    let snapshot: DraftSnapshot =
        serde_json::from_slice(&snapshot_bytes).map_err(|error| error.to_string())?;
    match (snapshot.imap_uid, snapshot.imap_uid_validity) {
        (Some(uid), Some(validity)) if uid > 0 && validity > 0 => Ok(Some((uid, validity))),
        _ => Ok(None),
    }
}

pub(crate) fn draft_snapshot_append_unconfirmed(
    store: &MailboxStore,
    paths: &AppPaths,
    draft_message_id: Uuid,
) -> Result<bool, String> {
    let body_ref = store
        .message_body_ref(draft_message_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("draft {draft_message_id} body is missing"))?;
    let blobs = BlobStore::open_app_blobs(paths).map_err(|error| error.to_string())?;
    let snapshot_bytes = blobs.read(&body_ref).map_err(|error| error.to_string())?;
    let snapshot: DraftSnapshot =
        serde_json::from_slice(&snapshot_bytes).map_err(|error| error.to_string())?;
    Ok(snapshot.imap_append_unconfirmed)
}

pub(crate) fn patch_draft_snapshot_json(
    store: &MailboxStore,
    paths: &AppPaths,
    draft_message_id: Uuid,
    patch: impl FnOnce(&mut serde_json::Value),
) -> Result<(), String> {
    let old_ref = store
        .message_body_ref(draft_message_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("draft {draft_message_id} body is missing"))?;
    let blobs = BlobStore::open_app_blobs(paths).map_err(|error| error.to_string())?;
    let snapshot_bytes = blobs.read(&old_ref).map_err(|error| error.to_string())?;
    let mut snapshot: serde_json::Value =
        serde_json::from_slice(&snapshot_bytes).map_err(|error| error.to_string())?;
    patch(&mut snapshot);
    let encoded = serde_json::to_vec(&snapshot).map_err(|error| error.to_string())?;
    let new_ref = blobs
        .put_message_body(Uuid::new_v4(), &encoded)
        .map_err(|error| error.to_string())?;
    let result = {
        let _guard = blobs
            .acquire_inflight_guard(&new_ref)
            .map_err(|error| error.to_string())?;
        store.swap_compose_body_ref(draft_message_id, &old_ref, &new_ref)
    };
    let orphan = if matches!(result, Ok(true)) {
        old_ref
    } else {
        new_ref
    };
    if let Ok(orphans) = store.filter_orphaned_blob_refs(&[orphan]) {
        let _ = blobs.delete_refs(&orphans);
    }
    if result.map_err(|error| error.to_string())? {
        Ok(())
    } else {
        Err("草稿已发生变化，请重试更新".to_owned())
    }
}
