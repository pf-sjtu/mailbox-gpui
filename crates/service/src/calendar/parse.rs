use super::*;

pub(crate) fn parse_calendar_reminder_method(
    value: &str,
) -> Result<CalendarReminderMethod, String> {
    match value {
        "display" => Ok(CalendarReminderMethod::Display),
        "email" => Ok(CalendarReminderMethod::Email),
        other => Err(format!("unknown calendar reminder method: {other}")),
    }
}

pub(crate) fn parse_calendar_invite_response(
    value: &str,
) -> Result<CalendarInviteResponse, String> {
    match value {
        "accepted" => Ok(CalendarInviteResponse::Accepted),
        "declined" => Ok(CalendarInviteResponse::Declined),
        "tentative" => Ok(CalendarInviteResponse::Tentative),
        other => Err(format!("unknown calendar invite response: {other}")),
    }
}

pub(crate) fn parse_calendar_sync_provider(
    value: &str,
) -> Result<CalendarSyncProviderKind, String> {
    CalendarSyncProviderKind::parse(value)
        .ok_or_else(|| format!("unknown calendar sync provider: {value}"))
}

pub(crate) fn parse_calendar_sync_operation_kind(
    value: &str,
) -> Result<CalendarSyncOperationKind, String> {
    CalendarSyncOperationKind::parse(value)
        .ok_or_else(|| format!("unknown calendar sync operation kind: {value}"))
}

pub(crate) fn parse_calendar_sync_operation_status(
    value: &str,
) -> Result<CalendarSyncOperationStatus, String> {
    CalendarSyncOperationStatus::parse(value)
        .ok_or_else(|| format!("unknown calendar sync operation status: {value}"))
}
