use super::*;

pub(crate) const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// 把 UID 列表压成 IMAP 序列集（相邻合并为区间）。
pub(crate) fn format_uid_set(uids: &[u32]) -> String {
    if uids.is_empty() {
        return String::new();
    }
    let mut sorted = uids.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut parts = Vec::new();
    let mut start = sorted[0];
    let mut prev = sorted[0];
    for &uid in &sorted[1..] {
        if uid == prev.saturating_add(1) {
            prev = uid;
            continue;
        }
        if start == prev {
            parts.push(start.to_string());
        } else {
            parts.push(format!("{start}:{prev}"));
        }
        start = uid;
        prev = uid;
    }
    if start == prev {
        parts.push(start.to_string());
    } else {
        parts.push(format!("{start}:{prev}"));
    }
    parts.join(",")
}

/// 当前 UTC 往前 `days` 天的 IMAP `SINCE` 日期串（如 `09-Mar-2026`）。
#[must_use]
pub fn imap_since_date_days_ago(days: u32) -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let secs = now.saturating_sub(i64::from(days).saturating_mul(86_400));
    // 简易 UTC 年月日（足够 IMAP SINCE）
    let days_since_epoch = secs.div_euclid(86_400);
    let (y, m, d) = civil_from_days(days_since_epoch);
    format!("{d:02}-{}-{y}", MONTHS[(m - 1) as usize])
}

/// Howard Hinnant `civil_from_days`（UTC 日序 → 年月日）。
// Hinnant civil_from_days 整数日序换算。
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]
pub(crate) fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 }.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m as u32, d as u32)
}

pub(crate) fn delete_orphan_blobs(blob_dir: Option<&Path>, orphans: &[String]) {
    if orphans.is_empty() {
        return;
    }
    let Some(dir) = blob_dir else {
        return;
    };
    if let Ok(blobs) = BlobStore::open(dir) {
        let _ = blobs.delete_refs(orphans);
    }
}

pub(crate) async fn mark_delivery_baseline_after_success(
    db: &DbService,
    account_id: AccountId,
    folder_id: mailbox_core::FolderId,
) -> AppResult<()> {
    db.write(move |store| store.mark_folder_delivery_baseline(account_id, folder_id))
        .await
}

pub(crate) fn replay_flags(
    store: &MailboxStore,
    mappings: &[ImapMessageUid],
    remote_flags: Vec<ImapUidFlags>,
) -> AppResult<usize> {
    let message_by_uid = mappings
        .iter()
        .map(|mapping| (mapping.uid, mapping.message_id))
        .collect::<HashMap<_, _>>();
    let mut replayed = 0;
    for flags in remote_flags {
        if let Some(message_id) = message_by_uid.get(&flags.uid) {
            store.update_message_flags(*message_id, Some(flags.seen), Some(flags.flagged))?;
            replayed += 1;
        }
    }
    Ok(replayed)
}

pub(crate) fn new_message_rows(
    store: &MailboxStore,
    request: &ImapFolderSyncRequest<'_>,
    uid_validity: u64,
    envelopes: Vec<ImapEnvelope>,
) -> AppResult<(Vec<ImapEnvelopeIngest>, usize)> {
    let mut rows = Vec::new();
    let mut skipped_existing = 0;
    for envelope in envelopes {
        if store
            .message_id_by_imap_uid(
                request.account_id,
                request.folder.id,
                uid_validity,
                envelope.uid,
            )?
            .is_some()
        {
            skipped_existing += 1;
            continue;
        }
        rows.push(envelope_ingest(
            request.account_id,
            request.folder.id,
            uid_validity,
            &envelope,
        ));
    }
    Ok((rows, skipped_existing))
}

/// 将已从服务端验证的信封转换成本地存储行和对应 UID 坐标。
#[must_use]
pub fn envelope_ingest(
    account_id: AccountId,
    folder_id: mailbox_core::FolderId,
    uid_validity: u64,
    envelope: &ImapEnvelope,
) -> ImapEnvelopeIngest {
    let message = envelope_to_message(account_id, folder_id, envelope);
    ImapEnvelopeIngest {
        mapping: ImapMessageUid {
            account_id,
            folder_id,
            message_id: message.id,
            uid_validity,
            uid: envelope.uid,
        },
        envelope: message,
        wire_size: envelope.wire_size,
    }
}

pub(crate) fn envelope_to_message(
    account_id: AccountId,
    folder_id: mailbox_core::FolderId,
    envelope: &ImapEnvelope,
) -> MessageEnvelope {
    let subject = envelope
        .subject
        .clone()
        .unwrap_or_else(|| "(no subject)".to_owned());
    MessageEnvelope {
        id: Uuid::new_v4(),
        account_id,
        folder_id,
        from: EmailAddress {
            display_name: envelope.from_display_name.clone(),
            address: envelope.from_address.clone().unwrap_or_default(),
        },
        snippet: subject.clone(),
        subject,
        seen: envelope.seen,
        flagged: envelope.flagged,
        pinned: false,
        has_attachment: envelope.has_attachment,
        date_epoch: envelope.date_epoch,
        thread_id: None,
        rfc_message_id: envelope.rfc_message_id.clone(),
        in_reply_to: envelope.in_reply_to.clone(),
        snoozed_until_epoch: None,
        category_bucket: None,
        sub_kind: None,
        extracted_code: None,
        is_vip: false,
    }
}

pub(crate) fn folder_state(
    folder_id: mailbox_core::FolderId,
    uid_validity: u64,
    uid_next: u64,
    highest_modseq: Option<u64>,
    last_uid: u64,
) -> ImapFolderState {
    let cursor_json = serde_json::json!({ "last_uid": last_uid }).to_string();
    ImapFolderState {
        folder_id,
        uid_validity: Some(uid_validity),
        uid_next: Some(uid_next),
        highest_modseq,
        cursor_json,
        error_json: None,
    }
}

pub(crate) fn u32_from_u64(value: u64) -> AppResult<u32> {
    u32::try_from(value)
        .map_err(|error| AppError::validation("IMAP_UID_OUT_OF_RANGE", error.to_string()))
}

pub(crate) fn lock_store(store: &Mutex<MailboxStore>) -> AppResult<MutexGuard<'_, MailboxStore>> {
    store.lock().map_err(|error| AppError::Internal {
        code: "MAILBOX_STORE_LOCK_POISONED".to_owned(),
        message: error.to_string(),
        retryable: false,
    })
}

pub(crate) fn page_offset(page: u32, page_size: u32) -> AppResult<u32> {
    page.checked_mul(page_size)
        .ok_or_else(|| AppError::validation("PAGE_OFFSET_OVERFLOW", "page offset overflow"))
}

pub(crate) fn required_imap_mapping(
    store: &MailboxStore,
    message_id: MessageId,
) -> AppResult<ImapMessageUid> {
    store
        .imap_uid_by_message_id(message_id)?
        .ok_or_else(|| AppError::NotFound {
            code: "IMAP_UID_MAPPING_NOT_FOUND".to_owned(),
            message: format!("imap uid mapping not found for message {message_id}"),
        })
}

pub(crate) fn ensure_account(expected: AccountId, actual: AccountId) -> AppResult<()> {
    if expected == actual {
        Ok(())
    } else {
        Err(AppError::validation(
            "IMAP_MAPPING_ACCOUNT_MISMATCH",
            format!("imap mapping account {actual} does not match backend account {expected}"),
        ))
    }
}

pub(crate) fn unsupported_backend_operation(code: &str, message: impl Into<String>) -> AppError {
    AppError::validation(code, message)
}
