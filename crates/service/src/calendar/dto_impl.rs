use super::*;

impl CalendarEventUpsertRequestDto {
    pub(crate) fn into_event(self) -> Result<CalendarEvent, String> {
        let event_id = self
            .event_id
            .as_deref()
            .map(Uuid::parse_str)
            .transpose()
            .map_err(|error| error.to_string())?
            .unwrap_or_else(Uuid::new_v4);
        Ok(CalendarEvent {
            id: event_id,
            account_id: Uuid::parse_str(&self.account_id).map_err(|error| error.to_string())?,
            title: self.title,
            start_epoch_secs: self.start_epoch_secs,
            end_epoch_secs: self.end_epoch_secs,
            all_day: self.all_day.unwrap_or(false),
            timezone: self.timezone,
            location: self.location,
            description: self.description,
            attendees: self
                .attendees
                .into_iter()
                .map(ComposeAddressDto::into_email)
                .collect(),
            reminders: self
                .reminders
                .into_iter()
                .map(|reminder| reminder.into_reminder(event_id))
                .collect::<Result<Vec<_>, _>>()?,
            rrule: self.rrule,
            rev: 1,
        })
    }
}

impl CalendarReminderDto {
    pub(crate) fn into_reminder(self, event_id: Uuid) -> Result<CalendarReminder, String> {
        Ok(CalendarReminder {
            id: self
                .reminder_id
                .as_deref()
                .map(Uuid::parse_str)
                .transpose()
                .map_err(|error| error.to_string())?
                .unwrap_or_else(Uuid::new_v4),
            event_id,
            offset_minutes: self.offset_minutes,
            method: parse_calendar_reminder_method(&self.method)?,
            triggered: self.triggered.unwrap_or(false),
        })
    }

    pub(crate) fn from_reminder(reminder: &CalendarReminder) -> Self {
        Self {
            reminder_id: Some(reminder.id.to_string()),
            event_id: Some(reminder.event_id.to_string()),
            offset_minutes: reminder.offset_minutes,
            method: reminder.method.as_str().to_owned(),
            triggered: Some(reminder.triggered),
        }
    }
}

impl CalendarEventDto {
    pub(crate) fn from_event(event: CalendarEvent) -> Self {
        Self {
            event_id: event.id.to_string(),
            account_id: event.account_id.to_string(),
            title: event.title,
            start_epoch_secs: event.start_epoch_secs,
            end_epoch_secs: event.end_epoch_secs,
            all_day: event.all_day,
            timezone: event.timezone,
            location: event.location,
            description: event.description,
            attendees: event
                .attendees
                .into_iter()
                .map(ComposeAddressDto::from_email)
                .collect(),
            reminders: event
                .reminders
                .iter()
                .map(CalendarReminderDto::from_reminder)
                .collect(),
            rrule: event.rrule,
            rev: event.rev,
        }
    }
}

impl CalendarInviteResultDto {
    pub(crate) fn from_result(result: CalendarInviteResult) -> Self {
        Self {
            method: result.method,
            partstat: result.partstat,
            event_id: result.event_id.map(|id| id.to_string()),
            rsvp_reply_required: result.rsvp_reply_required,
        }
    }
}

impl CalendarSyncStateUpsertRequestDto {
    pub(crate) fn into_state(self) -> Result<CalendarSyncState, String> {
        Ok(CalendarSyncState {
            account_id: Uuid::parse_str(&self.account_id).map_err(|error| error.to_string())?,
            provider: parse_calendar_sync_provider(&self.provider)?,
            calendar_id: self.calendar_id,
            cursor: self.cursor,
            ctag: self.ctag,
            delta_token: self.delta_token,
            last_synced_at_epoch_secs: self.last_synced_at_epoch_secs,
            last_error_json: self.last_error_json,
        })
    }
}

impl CalendarSyncStateDto {
    pub(crate) fn from_state(state: CalendarSyncState) -> Self {
        Self {
            account_id: state.account_id.to_string(),
            provider: state.provider.as_str().to_owned(),
            calendar_id: state.calendar_id,
            cursor: state.cursor,
            ctag: state.ctag,
            delta_token: state.delta_token,
            last_synced_at_epoch_secs: state.last_synced_at_epoch_secs,
            last_error_json: state.last_error_json,
        }
    }
}

impl CalendarSyncOperationEnqueueRequestDto {
    pub(crate) fn into_operation(self) -> Result<CalendarSyncOperation, String> {
        Ok(CalendarSyncOperation {
            id: self
                .operation_id
                .as_deref()
                .map(Uuid::parse_str)
                .transpose()
                .map_err(|error| error.to_string())?
                .unwrap_or_else(Uuid::new_v4),
            account_id: Uuid::parse_str(&self.account_id).map_err(|error| error.to_string())?,
            provider: parse_calendar_sync_provider(&self.provider)?,
            calendar_id: self.calendar_id,
            event_id: self
                .event_id
                .as_deref()
                .map(Uuid::parse_str)
                .transpose()
                .map_err(|error| error.to_string())?,
            kind: parse_calendar_sync_operation_kind(&self.kind)?,
            status: self
                .status
                .as_deref()
                .map(parse_calendar_sync_operation_status)
                .transpose()?
                .unwrap_or(CalendarSyncOperationStatus::Pending),
            payload_json: self.payload_json,
            remote_etag: self.remote_etag,
            created_at_epoch_secs: self.created_at_epoch_secs,
            completed_at_epoch_secs: self.completed_at_epoch_secs,
            error_json: self.error_json,
        })
    }
}

impl CalendarSyncOperationDto {
    pub(crate) fn from_operation(operation: CalendarSyncOperation) -> Self {
        Self {
            operation_id: operation.id.to_string(),
            account_id: operation.account_id.to_string(),
            provider: operation.provider.as_str().to_owned(),
            calendar_id: operation.calendar_id,
            event_id: operation.event_id.map(|id| id.to_string()),
            kind: operation.kind.as_str().to_owned(),
            status: operation.status.as_str().to_owned(),
            payload_json: operation.payload_json,
            remote_etag: operation.remote_etag,
            created_at_epoch_secs: operation.created_at_epoch_secs,
            completed_at_epoch_secs: operation.completed_at_epoch_secs,
            error_json: operation.error_json,
        }
    }
}

impl CalendarSyncConflictRecordRequestDto {
    pub(crate) fn into_conflict(self) -> Result<CalendarSyncConflict, String> {
        Ok(CalendarSyncConflict {
            id: self
                .conflict_id
                .as_deref()
                .map(Uuid::parse_str)
                .transpose()
                .map_err(|error| error.to_string())?
                .unwrap_or_else(Uuid::new_v4),
            account_id: Uuid::parse_str(&self.account_id).map_err(|error| error.to_string())?,
            provider: parse_calendar_sync_provider(&self.provider)?,
            calendar_id: self.calendar_id,
            event_id: Uuid::parse_str(&self.event_id).map_err(|error| error.to_string())?,
            local_rev: self.local_rev,
            remote_etag: self.remote_etag,
            remote_payload_json: self.remote_payload_json,
            detected_at_epoch_secs: self.detected_at_epoch_secs,
            resolved_at_epoch_secs: self.resolved_at_epoch_secs,
            resolution: self.resolution,
        })
    }
}

impl CalendarSyncConflictDto {
    pub(crate) fn from_conflict(conflict: CalendarSyncConflict) -> Self {
        Self {
            conflict_id: conflict.id.to_string(),
            account_id: conflict.account_id.to_string(),
            provider: conflict.provider.as_str().to_owned(),
            calendar_id: conflict.calendar_id,
            event_id: conflict.event_id.to_string(),
            local_rev: conflict.local_rev,
            remote_etag: conflict.remote_etag,
            remote_payload_json: conflict.remote_payload_json,
            detected_at_epoch_secs: conflict.detected_at_epoch_secs,
            resolved_at_epoch_secs: conflict.resolved_at_epoch_secs,
            resolution: conflict.resolution,
        }
    }
}
