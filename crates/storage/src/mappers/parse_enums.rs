use super::*;

pub(crate) fn special_use_as_str(special_use: SpecialUse) -> &'static str {
    special_use.as_str()
}

pub(crate) fn parse_special_use(value: Option<String>) -> AppResult<Option<SpecialUse>> {
    value
        .map(|raw| {
            SpecialUse::parse(&raw).ok_or_else(|| AppError::Storage {
                code: "UNKNOWN_SPECIAL_USE".to_owned(),
                message: format!("unknown folder special_use: {raw}"),
                retryable: false,
            })
        })
        .transpose()
}

pub(crate) fn socket_security_as_str(value: SocketSecurity) -> &'static str {
    match value {
        SocketSecurity::Ssl => "ssl",
        SocketSecurity::Starttls => "starttls",
    }
}

pub(crate) fn parse_socket_security(value: &str) -> AppResult<SocketSecurity> {
    match value {
        "ssl" => Ok(SocketSecurity::Ssl),
        "starttls" => Ok(SocketSecurity::Starttls),
        other => Err(AppError::Storage {
            code: "SERVER_CONFIG_INVALID_SECURITY".to_owned(),
            message: format!("unsupported socket security in database: {other}"),
            retryable: false,
        }),
    }
}

pub(crate) fn parse_proxy_kind(value: &str) -> AppResult<ProxyKind> {
    ProxyKind::parse(value).ok_or_else(|| AppError::Storage {
        code: "UNKNOWN_PROXY_KIND".to_owned(),
        message: format!("unknown proxy kind in database: {value}"),
        retryable: false,
    })
}

pub(crate) fn parse_contact_source(value: &str) -> AppResult<ContactSource> {
    match value {
        "manual" => Ok(ContactSource::Manual),
        "imported" => Ok(ContactSource::Imported),
        "auto_from_mail" => Ok(ContactSource::AutoFromMail),
        "enterprise" => Ok(ContactSource::Enterprise),
        other => Err(AppError::validation(
            "CONTACT_SOURCE_INVALID",
            format!("invalid contact source: {other}"),
        )),
    }
}

pub(crate) fn parse_contact_email_kind(value: &str) -> AppResult<ContactEmailKind> {
    match value {
        "work" => Ok(ContactEmailKind::Work),
        "home" => Ok(ContactEmailKind::Home),
        "other" => Ok(ContactEmailKind::Other),
        other => Err(AppError::validation(
            "CONTACT_EMAIL_KIND_INVALID",
            format!("invalid contact email kind: {other}"),
        )),
    }
}

pub(crate) fn parse_contact_phone_kind(value: &str) -> AppResult<ContactPhoneKind> {
    match value {
        "work" => Ok(ContactPhoneKind::Work),
        "home" => Ok(ContactPhoneKind::Home),
        "mobile" => Ok(ContactPhoneKind::Mobile),
        "other" => Ok(ContactPhoneKind::Other),
        other => Err(AppError::validation(
            "CONTACT_PHONE_KIND_INVALID",
            format!("invalid contact phone kind: {other}"),
        )),
    }
}

pub(crate) fn parse_account_status(value: &str) -> AppResult<AccountStatus> {
    // 兼容历史 Debug 形态（Active/NeedsAuth）与 snake_case（active/needs_auth）。
    match value.trim() {
        "Active" | "active" => Ok(AccountStatus::Active),
        "Disabled" | "disabled" => Ok(AccountStatus::Disabled),
        "NeedsAuth" | "needs_auth" => Ok(AccountStatus::NeedsAuth),
        "Error" | "error" => Ok(AccountStatus::Error),
        "PendingCleanup" | "pending_cleanup" => Ok(AccountStatus::PendingCleanup),
        other => Err(AppError::Storage {
            code: "UNKNOWN_ACCOUNT_STATUS".to_owned(),
            message: format!("unknown account status: {other}"),
            retryable: false,
        }),
    }
}

pub(crate) fn parse_calendar_reminder_method(value: &str) -> AppResult<CalendarReminderMethod> {
    match value {
        "display" => Ok(CalendarReminderMethod::Display),
        "email" => Ok(CalendarReminderMethod::Email),
        other => Err(AppError::validation(
            "CALENDAR_REMINDER_METHOD_INVALID",
            format!("invalid calendar reminder method: {other}"),
        )),
    }
}

pub(crate) fn parse_calendar_sync_provider(value: &str) -> AppResult<CalendarSyncProviderKind> {
    CalendarSyncProviderKind::parse(value).ok_or_else(|| {
        AppError::validation(
            "CALENDAR_SYNC_PROVIDER_INVALID",
            format!("invalid calendar sync provider: {value}"),
        )
    })
}

pub(crate) fn parse_calendar_sync_operation_kind(
    value: &str,
) -> AppResult<CalendarSyncOperationKind> {
    CalendarSyncOperationKind::parse(value).ok_or_else(|| {
        AppError::validation(
            "CALENDAR_SYNC_OPERATION_KIND_INVALID",
            format!("invalid calendar sync operation kind: {value}"),
        )
    })
}

pub(crate) fn parse_calendar_sync_operation_status(
    value: &str,
) -> AppResult<CalendarSyncOperationStatus> {
    CalendarSyncOperationStatus::parse(value).ok_or_else(|| {
        AppError::validation(
            "CALENDAR_SYNC_OPERATION_STATUS_INVALID",
            format!("invalid calendar sync operation status: {value}"),
        )
    })
}

pub(crate) fn parse_notification_mode(value: &str) -> AppResult<NotificationMode> {
    NotificationMode::parse(value).ok_or_else(|| {
        AppError::validation(
            "NOTIFICATION_MODE_INVALID",
            format!("invalid notification mode: {value}"),
        )
    })
}

pub(crate) fn parse_task_priority(value: &str) -> AppResult<TaskPriority> {
    match value {
        "low" => Ok(TaskPriority::Low),
        "normal" => Ok(TaskPriority::Normal),
        "high" => Ok(TaskPriority::High),
        other => Err(AppError::validation(
            "TASK_PRIORITY_INVALID",
            format!("invalid task priority: {other}"),
        )),
    }
}

pub(crate) fn parse_task_status(value: &str) -> AppResult<TaskStatus> {
    match value {
        "open" => Ok(TaskStatus::Open),
        "completed" => Ok(TaskStatus::Completed),
        other => Err(AppError::validation(
            "TASK_STATUS_INVALID",
            format!("invalid task status: {other}"),
        )),
    }
}

pub(crate) fn parse_crypto_key_kind(value: &str) -> AppResult<CryptoKeyKind> {
    CryptoKeyKind::parse(value).ok_or_else(|| {
        AppError::validation(
            "CRYPTO_KEY_KIND_INVALID",
            format!("invalid crypto key kind: {value}"),
        )
    })
}

pub(crate) fn parse_crypto_trust_level(value: &str) -> AppResult<CryptoTrustLevel> {
    CryptoTrustLevel::parse(value).ok_or_else(|| {
        AppError::validation(
            "CRYPTO_TRUST_LEVEL_INVALID",
            format!("invalid crypto trust level: {value}"),
        )
    })
}

pub(crate) fn parse_protocol_kind(value: &str) -> AppResult<mailbox_core::ProtocolKind> {
    match value {
        "ImapSmtp" => Ok(mailbox_core::ProtocolKind::ImapSmtp),
        "Pop3Smtp" => Ok(mailbox_core::ProtocolKind::Pop3Smtp),
        "Jmap" => Ok(mailbox_core::ProtocolKind::Jmap),
        "Exchange" => Ok(mailbox_core::ProtocolKind::Exchange),
        "TempEmail" => Ok(mailbox_core::ProtocolKind::TempEmail),
        other => Err(AppError::Storage {
            code: "UNKNOWN_PROTOCOL_KIND".to_owned(),
            message: format!("unknown protocol kind: {other}"),
            retryable: false,
        }),
    }
}

pub(crate) fn parse_auth_type(value: &str) -> AppResult<mailbox_core::AuthType> {
    match value {
        "Password" => Ok(mailbox_core::AuthType::Password),
        "OAuth2" => Ok(mailbox_core::AuthType::OAuth2),
        "AppPassword" => Ok(mailbox_core::AuthType::AppPassword),
        other => Err(AppError::Storage {
            code: "UNKNOWN_AUTH_TYPE".to_owned(),
            message: format!("unknown auth type: {other}"),
            retryable: false,
        }),
    }
}

pub(crate) fn parse_outbox_operation_kind(raw: &str) -> AppResult<OutboxOperationKind> {
    OutboxOperationKind::parse(raw).ok_or_else(|| AppError::Storage {
        code: "OUTBOX_KIND_INVALID".to_owned(),
        message: format!("unknown outbox operation kind: {raw}"),
        retryable: false,
    })
}

pub(crate) fn parse_outbox_operation_status(raw: &str) -> AppResult<OutboxOperationStatus> {
    OutboxOperationStatus::parse(raw).ok_or_else(|| AppError::Storage {
        code: "OUTBOX_STATUS_INVALID".to_owned(),
        message: format!("unknown outbox operation status: {raw}"),
        retryable: false,
    })
}

pub(crate) fn parse_scheduled_send_status(raw: &str) -> AppResult<ScheduledSendStatus> {
    ScheduledSendStatus::parse(raw).ok_or_else(|| AppError::Storage {
        code: "SCHEDULED_SEND_STATUS_INVALID".to_owned(),
        message: format!("unknown scheduled send status: {raw}"),
        retryable: false,
    })
}

pub(crate) fn read_port(row: &rusqlite::Row<'_>, index: usize) -> AppResult<u16> {
    let value = row
        .get::<_, i64>(index)
        .map_err(|error| storage_error(&error))?;
    u16::try_from(value).map_err(|error| AppError::Storage {
        code: "SERVER_CONFIG_INVALID_PORT".to_owned(),
        message: error.to_string(),
        retryable: false,
    })
}

pub(crate) fn u64_to_i64(value: u64) -> AppResult<i64> {
    i64::try_from(value).map_err(|error| AppError::Storage {
        code: "INTEGER_OVERFLOW".to_owned(),
        message: error.to_string(),
        retryable: false,
    })
}

pub(crate) fn optional_u64_to_i64(value: Option<u64>) -> AppResult<Option<i64>> {
    value.map(u64_to_i64).transpose()
}

pub(crate) fn i64_to_u64(value: i64) -> AppResult<u64> {
    u64::try_from(value).map_err(|error| AppError::Storage {
        code: "INTEGER_UNDERFLOW".to_owned(),
        message: error.to_string(),
        retryable: false,
    })
}

pub(crate) fn optional_i64_to_u64(value: Option<i64>) -> AppResult<Option<u64>> {
    value.map(i64_to_u64).transpose()
}

pub(crate) fn i64_to_u32(value: i64) -> AppResult<u32> {
    u32::try_from(value).map_err(|error| AppError::Storage {
        code: "INTEGER_OUT_OF_RANGE".to_owned(),
        message: error.to_string(),
        retryable: false,
    })
}

pub(crate) fn i64_to_u16(value: i64) -> AppResult<u16> {
    u16::try_from(value).map_err(|error| AppError::Storage {
        code: "INTEGER_OUT_OF_RANGE".to_owned(),
        message: error.to_string(),
        retryable: false,
    })
}

pub(crate) fn i64_to_i32(value: i64) -> AppResult<i32> {
    i32::try_from(value).map_err(|error| AppError::Storage {
        code: "INTEGER_OUT_OF_RANGE".to_owned(),
        message: error.to_string(),
        retryable: false,
    })
}

pub(crate) fn sqlite_bool(value: bool) -> i64 {
    i64::from(value)
}

pub(crate) fn sqlite_bool_from_i64(value: i64) -> bool {
    value != 0
}
