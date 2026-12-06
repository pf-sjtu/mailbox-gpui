use super::*;

pub(crate) fn thread_id_for_message(message: &MessageEnvelope) -> mailbox_core::ThreadId {
    compute_thread_id(message.account_id, &message.subject, &message.from.address)
}

pub(crate) fn storage_error(error: &rusqlite::Error) -> AppError {
    AppError::Storage {
        code: "SQLITE_ERROR".to_owned(),
        message: error.to_string(),
        retryable: false,
    }
}

pub(crate) fn storage_serialize_error(error: &serde_json::Error) -> AppError {
    AppError::Storage {
        code: "JSON_SERIALIZE_ERROR".to_owned(),
        message: error.to_string(),
        retryable: false,
    }
}

pub(crate) fn json_storage_error(error: &serde_json::Error) -> AppError {
    AppError::Storage {
        code: "JSON_PARSE_ERROR".to_owned(),
        message: error.to_string(),
        retryable: false,
    }
}

#[cfg(feature = "sqlcipher")]
pub(crate) fn validate_passphrase(passphrase: &str) -> AppResult<()> {
    if passphrase.is_empty() {
        return Err(AppError::validation(
            "EMPTY_DATABASE_PASSPHRASE",
            "database passphrase must not be empty",
        ));
    }
    Ok(())
}

#[cfg(feature = "sqlcipher")]
pub(crate) fn sqlite_string_literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

pub(crate) fn sqlcipher_unavailable_error() -> AppError {
    AppError::Storage {
        code: "SQLCIPHER_UNAVAILABLE".to_owned(),
        message: "mailbox-storage was built without SQLCipher support".to_owned(),
        retryable: false,
    }
}

pub(crate) fn app_error_to_rusqlite_error(column: usize, error: AppError) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, Box::new(error))
}

pub(crate) fn account_not_found(account_id: mailbox_core::AccountId) -> AppError {
    AppError::NotFound {
        code: "ACCOUNT_NOT_FOUND".to_owned(),
        message: format!("account not found: {account_id}"),
    }
}

pub(crate) fn folder_not_found(folder_id: mailbox_core::FolderId) -> AppError {
    AppError::NotFound {
        code: "FOLDER_NOT_FOUND".to_owned(),
        message: format!("folder not found: {folder_id}"),
    }
}

pub(crate) fn message_not_found(message_id: mailbox_core::MessageId) -> AppError {
    AppError::NotFound {
        code: "MESSAGE_NOT_FOUND".to_owned(),
        message: format!("message {message_id} not found"),
    }
}

pub(crate) fn contact_not_found(contact_id: mailbox_core::ContactId) -> AppError {
    AppError::NotFound {
        code: "CONTACT_NOT_FOUND".to_owned(),
        message: format!("contact not found: {contact_id}"),
    }
}

pub(crate) fn contact_group_not_found(group_id: mailbox_core::ContactGroupId) -> AppError {
    AppError::NotFound {
        code: "CONTACT_GROUP_NOT_FOUND".to_owned(),
        message: format!("contact group not found: {group_id}"),
    }
}

pub(crate) fn calendar_event_not_found(event_id: mailbox_core::CalendarEventId) -> AppError {
    AppError::NotFound {
        code: "CALENDAR_EVENT_NOT_FOUND".to_owned(),
        message: format!("calendar event not found: {event_id}"),
    }
}

pub(crate) fn calendar_reminder_not_found(
    reminder_id: mailbox_core::CalendarReminderId,
) -> AppError {
    AppError::NotFound {
        code: "CALENDAR_REMINDER_NOT_FOUND".to_owned(),
        message: format!("calendar reminder not found: {reminder_id}"),
    }
}

pub(crate) fn calendar_sync_state_not_found(
    account_id: mailbox_core::AccountId,
    provider: CalendarSyncProviderKind,
    calendar_id: &str,
) -> AppError {
    AppError::NotFound {
        code: "CALENDAR_SYNC_STATE_NOT_FOUND".to_owned(),
        message: format!(
            "calendar sync state not found: account={account_id}, provider={}, calendar={calendar_id}",
            provider.as_str()
        ),
    }
}

pub(crate) fn calendar_sync_operation_not_found(
    operation_id: mailbox_core::CalendarSyncOperationId,
) -> AppError {
    AppError::NotFound {
        code: "CALENDAR_SYNC_OPERATION_NOT_FOUND".to_owned(),
        message: format!("calendar sync operation not found: {operation_id}"),
    }
}

pub(crate) fn calendar_sync_conflict_not_found(
    conflict_id: mailbox_core::CalendarSyncConflictId,
) -> AppError {
    AppError::NotFound {
        code: "CALENDAR_SYNC_CONFLICT_NOT_FOUND".to_owned(),
        message: format!("calendar sync conflict not found: {conflict_id}"),
    }
}

pub(crate) fn task_not_found(task_id: mailbox_core::TaskId) -> AppError {
    AppError::NotFound {
        code: "TASK_NOT_FOUND".to_owned(),
        message: format!("task not found: {task_id}"),
    }
}

pub(crate) fn outbox_operation_not_found(
    operation_id: mailbox_core::OutboxOperationId,
) -> AppError {
    AppError::NotFound {
        code: "OUTBOX_OPERATION_NOT_FOUND".to_owned(),
        message: format!("outbox operation not found: {operation_id}"),
    }
}

pub(crate) fn scheduled_send_not_found(
    scheduled_send_id: mailbox_core::ScheduledSendId,
) -> AppError {
    AppError::NotFound {
        code: "SCHEDULED_SEND_NOT_FOUND".to_owned(),
        message: format!("scheduled send not found: {scheduled_send_id}"),
    }
}
