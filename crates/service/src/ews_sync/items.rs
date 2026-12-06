use super::*;

/// EWS 正文待拉标记：`body_ref` 前缀，避免走 IMAP UID 映射。
pub(crate) const EWS_BODY_REF_PREFIX: &str = "ews-item:";

pub(crate) fn ews_item_id_from_body_ref(body_ref: &str) -> Option<&str> {
    body_ref
        .strip_prefix(EWS_BODY_REF_PREFIX)
        .map(str::trim)
        .filter(|id| !id.is_empty())
}

/// 本地文件夹 path → EWS `MoveItem` 目标（distinguished 名或 `FolderId`）。
pub(crate) fn ews_move_target_from_folder_path(
    path: &str,
) -> Result<(Option<String>, Option<String>), String> {
    let trimmed = path.trim();
    if let Some(folder_id) = trimmed.strip_prefix("ews:") {
        let folder_id = folder_id.trim();
        if folder_id.is_empty() {
            return Err("EWS folder id missing from path".to_owned());
        }
        return Ok((None, Some(folder_id.to_owned())));
    }
    let lower = trimmed.to_ascii_lowercase();
    let distinguished = match lower.as_str() {
        "inbox" => "inbox",
        "sentitems" | "sent" => "sentitems",
        "drafts" => "drafts",
        "deleteditems" | "trash" => "deleteditems",
        "junkemail" | "junk" => "junkemail",
        "archive" => "archive",
        other if DISTINGUISHED_PATHS.contains(&other) => other,
        _ => {
            return Err(format!("无法把本地文件夹 path 映射为 EWS 目标: {trimmed}"));
        }
    };
    Ok((Some(distinguished.to_owned()), None))
}

pub(crate) fn upsert_ews_item_with_delivery(
    store: &MailboxStore,
    account_id: Uuid,
    folder_id: Uuid,
    item: &EwsItem,
    is_new_delivery: bool,
) -> Result<bool, String> {
    if item.item_id.is_empty() {
        return Ok(false);
    }
    let mapped = store
        .local_message_id_for_ews_item(account_id, &item.item_id)
        .map_err(|error| error.to_string())?;
    let message_id =
        mapped.unwrap_or_else(|| MailboxStore::initial_ews_message_id(account_id, &item.item_id));
    let date_epoch = parse_ews_datetime_epoch(&item.date_received);
    let snippet = normalize_ews_preview(item.preview.as_deref().unwrap_or_default());
    if let Ok(existing) = store.message_envelope(message_id) {
        if mapped.is_none() {
            // 已移动邮件的本地 UUID 可能仍对应旧 ItemId，旧文件夹事件不能把它改回去。
            return Ok(false);
        }
        // 回填旧错误日期（3996 年 bug）
        if let Some(new_epoch) = date_epoch {
            let bad = existing.date_epoch.is_none_or(is_implausible_mail_epoch);
            if bad {
                let _ = store.update_message_date_epoch(message_id, new_epoch);
            }
        }
        if store
            .ews_item_id(message_id)
            .map_err(|error| error.to_string())?
            .is_none()
        {
            store
                .set_ews_item_id(message_id, &item.item_id)
                .map_err(|error| error.to_string())?;
        }
        if (existing.snippet.trim().is_empty()
            || mailbox_core::preview::damaged_preview(&existing.snippet))
            && !snippet.is_empty()
        {
            store
                .backfill_ews_preview(account_id, message_id, &item.item_id, &snippet)
                .map_err(|error| error.to_string())?;
        }
        if let Some(rfc_id) = item.internet_message_id.as_deref() {
            store
                .backfill_ews_internet_message_id(message_id, &item.item_id, rfc_id)
                .map_err(|error| error.to_string())?;
        }
        return Ok(false);
    }
    let from = parse_from(&item.from);
    let envelope = MessageEnvelope {
        id: message_id,
        account_id,
        folder_id,
        from,
        subject: if item.subject.trim().is_empty() {
            "(无主题)".to_owned()
        } else {
            item.subject.clone()
        },
        snippet,
        seen: item.is_read,
        flagged: false,
        pinned: false,
        has_attachment: item.has_attachments,
        date_epoch,
        thread_id: None,
        rfc_message_id: item.internet_message_id.clone(),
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
    // EWS 落库不走 IMAP 批量 commit 的 FTS 路径，必须在此即时索引，否则搜索长期漏信。
    let sender = match envelope
        .from
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(name) => format!("{name} {}", envelope.from.address),
        None => envelope.from.address.clone(),
    };
    store
        .index_message_content(
            message_id,
            &sender,
            "",
            &envelope.subject,
            &envelope.snippet,
            "",
        )
        .map_err(|error| error.to_string())?;
    store
        .set_ews_item_id(message_id, &item.item_id)
        .map_err(|error| error.to_string())?;
    Ok(true)
}

pub(super) fn normalize_ews_preview(preview: &str) -> String {
    if preview.contains('\u{fffd}') {
        return String::new();
    }
    let preview = mailbox_core::preview::strip_image_placeholders(preview);
    let snippet: String = preview
        .split_whitespace()
        .enumerate()
        .flat_map(|(index, word)| {
            (index > 0)
                .then_some(' ')
                .into_iter()
                .chain(word.chars().filter(|ch| !ch.is_control()))
        })
        .take(160)
        .collect();
    snippet.trim_end().to_owned()
}
