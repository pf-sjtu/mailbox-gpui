use super::*;

pub(crate) fn ensure_temp_mail_folders(
    store: &MailboxStore,
    account_id: Uuid,
) -> Result<(Folder, Folder), String> {
    let existing = store
        .list_folders(account_id)
        .map_err(|error| error.to_string())?;
    let inbox = if let Some(folder) = existing
        .iter()
        .find(|folder| folder.special_use == Some(SpecialUse::Inbox))
        .cloned()
    {
        folder
    } else {
        let folder = Folder {
            id: Uuid::new_v5(&account_id, b"mailbox:temp-email:folder:INBOX"),
            account_id,
            name: "INBOX".to_owned(),
            path: "INBOX".to_owned(),
            special_use: Some(SpecialUse::Inbox),
            subscribed: true,
            parent_id: None,
        };
        store
            .upsert_folder(&folder)
            .map_err(|error| error.to_string())?;
        store
            .upsert_folder_local_meta(&mailbox_core::FolderLocalMeta {
                folder_id: folder.id,
                color: None,
                local_only: true,
                sort_order: Some(0),
            })
            .map_err(|error| error.to_string())?;
        folder
    };
    let sent = if let Some(folder) = existing
        .iter()
        .find(|folder| folder.special_use == Some(SpecialUse::Sent))
        .cloned()
    {
        folder
    } else {
        let folder = Folder {
            id: Uuid::new_v5(&account_id, b"mailbox:temp-email:folder:Sent"),
            account_id,
            name: "Sent".to_owned(),
            path: "Sent".to_owned(),
            special_use: Some(SpecialUse::Sent),
            subscribed: true,
            parent_id: None,
        };
        store
            .upsert_folder(&folder)
            .map_err(|error| error.to_string())?;
        store
            .upsert_folder_local_meta(&mailbox_core::FolderLocalMeta {
                folder_id: folder.id,
                color: None,
                local_only: true,
                sort_order: Some(1),
            })
            .map_err(|error| error.to_string())?;
        folder
    };
    Ok((inbox, sent))
}

/// 将远端临时邮件落入本地信封 + 可选正文 blob。
pub(crate) fn persist_temp_mail_message(
    store: &MailboxStore,
    blobs: &BlobStore,
    account_id: Uuid,
    folder_id: Uuid,
    temp_address_id: Uuid,
    mail: &mailbox_backends::tempmail::TempMailMessage,
    pinned: bool,
) -> Result<Uuid, String> {
    persist_temp_mail_message_with_delivery(
        store,
        blobs,
        account_id,
        folder_id,
        temp_address_id,
        mail,
        pinned,
        false,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "兼容 pin 路径的既有纯 helper；同步生产路径已使用分段 DbService 流程"
)]
pub(crate) fn persist_temp_mail_message_with_delivery(
    store: &MailboxStore,
    blobs: &BlobStore,
    account_id: Uuid,
    folder_id: Uuid,
    temp_address_id: Uuid,
    mail: &mailbox_backends::tempmail::TempMailMessage,
    pinned: bool,
    is_new_delivery: bool,
) -> Result<Uuid, String> {
    let legacy_id = temp_mail_message_id(account_id, temp_address_id, mail.id);
    let legacy = super::archive_identity::legacy_mail(store, legacy_id)
        .map_err(|error| error.to_string())?;
    let (message_id, _) = super::archive_identity::inbox_identity(blobs, legacy_id, legacy, mail);
    let (text, _html) = parse_temp_mail_body(&mail.raw);
    let snippet_src = if text.trim().is_empty() {
        mail.subject.as_str()
    } else {
        text.as_str()
    };
    let snippet = snippet_src.chars().take(220).collect::<String>();
    if store.message_envelope(message_id).is_err() {
        let envelope = MessageEnvelope {
            id: message_id,
            account_id,
            folder_id,
            from: parse_from_address(&mail.source),
            subject: mail.subject.clone(),
            snippet,
            seen: false,
            flagged: false,
            pinned,
            has_attachment: false,
            date_epoch: temp_mail_date_epoch(mail),
            thread_id: None,
            rfc_message_id: None,
            in_reply_to: None,
            snoozed_until_epoch: None,
            category_bucket: None,
            sub_kind: None,
            extracted_code: None,
            is_vip: false,
        };
        store
            .insert_message_envelope_with_delivery(&envelope, is_new_delivery)
            .map_err(|error| error.to_string())?;
    }
    if !mail.raw.is_empty() && store.message_body_ref(message_id).ok().flatten().is_none() {
        let body_ref = blobs
            .put_message_body(message_id, mail.raw.as_bytes())
            .map_err(|error| error.to_string())?;
        store
            .set_message_body_ref(message_id, &body_ref)
            .map_err(|error| error.to_string())?;
    }
    Ok(message_id)
}

/// 将 sendbox 已发送记录落入本地 Sent 文件夹。
pub(crate) fn persist_temp_mail_sent(
    store: &MailboxStore,
    blobs: &BlobStore,
    account_id: Uuid,
    sent_folder_id: Uuid,
    temp_address_id: Uuid,
    account_email: &str,
    mail: &mailbox_backends::tempmail::TempMailSentMessage,
) -> Result<Uuid, String> {
    let target = super::sent_archive::SentArchiveTarget {
        account_id,
        folder_id: sent_folder_id,
        temp_address_id,
        account_email,
    };
    let legacy = super::archive_identity::legacy_mail(store, target.legacy_id(mail.id))
        .map_err(|error| error.to_string())?;
    let prepared = target
        .prepare(blobs, mail, legacy.as_ref())
        .map_err(|error| error.to_string())?;
    let id = prepared.envelope.id;
    prepared.commit(store).map_err(|error| error.to_string())?;
    Ok(id)
}
