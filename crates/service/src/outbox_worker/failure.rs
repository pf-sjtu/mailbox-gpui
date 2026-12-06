use super::*;

pub(super) fn write_outcome_unknown(error: &AppError) -> bool {
    matches!(error, AppError::Network { code, .. }
        if matches!(code.as_str(), "IMAP_WRITE_OUTCOME_UNKNOWN" | "EWS_WRITE_OUTCOME_UNKNOWN"))
}

/// 返回是否已安排普通重试；生产与协议替身回放共用同一落库边界。
pub(super) fn record_outbox_failure(
    store: &MailboxStore,
    id: Uuid,
    error: &AppError,
) -> AppResult<bool> {
    let error_json = serde_json::to_string(error).unwrap_or_else(|serialize_error| {
        format!(r#"{{"code":"ERROR_SERIALIZE_FAILED","message":"{serialize_error}"}}"#)
    });
    if write_outcome_unknown(error) {
        store.require_outbox_operation_remote_verification(id, &error_json)?;
        Ok(false)
    } else if error.is_retryable() {
        store.mark_outbox_operation_retry(id, &error_json)?;
        Ok(true)
    } else {
        store.mark_outbox_operation_failed(id, &error_json)?;
        Ok(false)
    }
}
