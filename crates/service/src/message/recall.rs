// message/recall 子领域的 helper 函数，从 message.rs 拆出。
#![allow(clippy::too_many_lines, clippy::too_many_arguments)]
#[allow(clippy::wildcard_imports)]
use crate::*;

pub(crate) fn message_recall_capability_for_store(
    store: &MailboxStore,
    config: &AppConfig,
    request: MessageRecallRequestDto,
) -> Result<MessageRecallCapabilityDto, String> {
    let MessageRecallRequestDto {
        message_id,
        sent_at_epoch_secs,
        now_epoch_secs,
        recall_window_secs,
    } = request;
    let message_id = Uuid::parse_str(&message_id).map_err(|error| error.to_string())?;
    let message = store
        .message_envelope(message_id)
        .map_err(|error| error.to_string())?;
    let account = store
        .account_by_id(message.account_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("account not found: {}", message.account_id))?;
    if let Err(reason) = account_allows_server_write_operations(&account, config) {
        return Ok(MessageRecallCapabilityDto {
            message_id: message_id.to_string(),
            supported: false,
            can_request: false,
            provider: None,
            expires_at_epoch_secs: None,
            reason,
        });
    }
    let expires_at_epoch_secs = sent_at_epoch_secs
        .zip(recall_window_secs)
        .map(|(sent_at, window)| sent_at.saturating_add(window.max(0)));
    if let (Some(expires_at), Some(now)) = (expires_at_epoch_secs, now_epoch_secs)
        && now > expires_at
    {
        return Ok(MessageRecallCapabilityDto {
            message_id: message_id.to_string(),
            supported: false,
            can_request: false,
            provider: None,
            expires_at_epoch_secs: Some(expires_at),
            reason: "message recall window has expired".to_owned(),
        });
    }
    let folder = store
        .folder_by_id(message.folder_id)
        .map_err(|error| error.to_string())?;
    if folder.special_use != Some(SpecialUse::Sent) {
        return Ok(MessageRecallCapabilityDto {
            message_id: message_id.to_string(),
            supported: false,
            can_request: false,
            provider: None,
            expires_at_epoch_secs,
            reason: "message recall is only considered for sent-folder messages".to_owned(),
        });
    }
    Ok(MessageRecallCapabilityDto {
        message_id: message_id.to_string(),
        supported: false,
        can_request: false,
        provider: account.email.split('@').nth(1).map(str::to_owned),
        expires_at_epoch_secs,
        reason: "no standard IMAP/SMTP recall capability is available for this account; proprietary provider recall is not configured".to_owned(),
    })
}

pub(crate) fn execute_message_recall(
    store: &MailboxStore,
    config: &AppConfig,
    request: MessageRecallRequestDto,
) -> Result<MessageRecallResultDto, String> {
    let capability = message_recall_capability_for_store(store, config, request)?;
    if capability.can_request && capability.supported {
        return Ok(MessageRecallResultDto {
            message_id: capability.message_id,
            status: "accepted".to_owned(),
            detail: "recall provider dispatch is not yet wired".to_owned(),
        });
    }
    let status = if capability.reason.contains("expired") {
        "expired"
    } else if capability.reason.contains("read-only") || capability.reason.contains("restricted") {
        "blocked"
    } else {
        "unsupported"
    };
    Ok(MessageRecallResultDto {
        message_id: capability.message_id,
        status: status.to_owned(),
        detail: capability.reason,
    })
}
