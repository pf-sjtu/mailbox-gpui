use super::*;

pub(crate) fn contact_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Contact> {
    Ok(Contact {
        id: parse_uuid_column(row, 0)?,
        account_id: parse_uuid_column(row, 1)?,
        display_name: row.get(2)?,
        family_name: row.get(3)?,
        given_name: row.get(4)?,
        sort_key: row.get(5)?,
        source: parse_contact_source(&row.get::<_, String>(6)?)
            .map_err(|error| app_error_to_rusqlite_error(6, error))?,
        organization: row.get(7)?,
        title: row.get(8)?,
        notes: row.get(9)?,
        vip: row.get::<_, i64>(10)? != 0,
        is_deleted: row.get::<_, i64>(11)? != 0,
        rev: row.get(12)?,
    })
}

pub(crate) fn contact_email_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ContactEmail> {
    Ok(ContactEmail {
        id: parse_uuid_column(row, 0)?,
        contact_id: parse_uuid_column(row, 1)?,
        address: row.get(2)?,
        kind: parse_contact_email_kind(&row.get::<_, String>(3)?)
            .map_err(|error| app_error_to_rusqlite_error(3, error))?,
        is_primary: row.get::<_, i64>(4)? != 0,
    })
}

pub(crate) fn contact_phone_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ContactPhone> {
    Ok(ContactPhone {
        id: parse_uuid_column(row, 0)?,
        contact_id: parse_uuid_column(row, 1)?,
        number: row.get(2)?,
        kind: parse_contact_phone_kind(&row.get::<_, String>(3)?)
            .map_err(|error| app_error_to_rusqlite_error(3, error))?,
    })
}

pub(crate) fn contact_group_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ContactGroup> {
    Ok(ContactGroup {
        id: parse_uuid_column(row, 0)?,
        account_id: parse_uuid_column(row, 1)?,
        name: row.get(2)?,
        color: row.get(3)?,
        sort_order: row.get(4)?,
        rev: row.get(5)?,
    })
}

pub(crate) fn contact_group_member_from_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<ContactGroupMember> {
    Ok(ContactGroupMember {
        group_id: parse_uuid_column(row, 0)?,
        contact_id: parse_uuid_column(row, 1)?,
    })
}

pub(crate) fn contact_autocomplete_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<(
    mailbox_core::ContactId,
    String,
    ContactSource,
    bool,
    String,
    String,
)> {
    Ok((
        parse_uuid_column(row, 0)?,
        row.get::<_, String>(1)?,
        parse_contact_source(&row.get::<_, String>(2)?)
            .map_err(|error| app_error_to_rusqlite_error(2, error))?,
        sqlite_bool_from_i64(row.get::<_, i64>(3)?),
        row.get::<_, String>(4)?,
        row.get::<_, String>(5)?,
    ))
}

pub(crate) fn calendar_event_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CalendarEvent> {
    Ok(CalendarEvent {
        id: parse_uuid_column(row, 0)?,
        account_id: parse_uuid_column(row, 1)?,
        title: row.get(2)?,
        start_epoch_secs: row.get(3)?,
        end_epoch_secs: row.get(4)?,
        all_day: sqlite_bool_from_i64(row.get::<_, i64>(5)?),
        timezone: row.get(6)?,
        location: row.get(7)?,
        description: row.get(8)?,
        rrule: row.get(9)?,
        rev: row.get(10)?,
        attendees: Vec::new(),
        reminders: Vec::new(),
    })
}

pub(crate) fn calendar_reminder_from_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<CalendarReminder> {
    Ok(CalendarReminder {
        id: parse_uuid_column(row, 0)?,
        event_id: parse_uuid_column(row, 1)?,
        offset_minutes: i64_to_i32(row.get(2)?)
            .map_err(|error| app_error_to_rusqlite_error(2, error))?,
        method: parse_calendar_reminder_method(&row.get::<_, String>(3)?)
            .map_err(|error| app_error_to_rusqlite_error(3, error))?,
        triggered: sqlite_bool_from_i64(row.get::<_, i64>(4)?),
    })
}

pub(crate) fn calendar_sync_state_from_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<CalendarSyncState> {
    Ok(CalendarSyncState {
        account_id: parse_uuid_column(row, 0)?,
        provider: parse_calendar_sync_provider(&row.get::<_, String>(1)?)
            .map_err(|error| app_error_to_rusqlite_error(1, error))?,
        calendar_id: row.get(2)?,
        cursor: row.get(3)?,
        ctag: row.get(4)?,
        delta_token: row.get(5)?,
        last_synced_at_epoch_secs: row.get(6)?,
        last_error_json: row.get(7)?,
    })
}

pub(crate) fn calendar_sync_operation_from_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<CalendarSyncOperation> {
    Ok(CalendarSyncOperation {
        id: parse_uuid_column(row, 0)?,
        account_id: parse_uuid_column(row, 1)?,
        provider: parse_calendar_sync_provider(&row.get::<_, String>(2)?)
            .map_err(|error| app_error_to_rusqlite_error(2, error))?,
        calendar_id: row.get(3)?,
        event_id: parse_optional_uuid_column(row, 4)?,
        kind: parse_calendar_sync_operation_kind(&row.get::<_, String>(5)?)
            .map_err(|error| app_error_to_rusqlite_error(5, error))?,
        status: parse_calendar_sync_operation_status(&row.get::<_, String>(6)?)
            .map_err(|error| app_error_to_rusqlite_error(6, error))?,
        payload_json: row.get(7)?,
        remote_etag: row.get(8)?,
        created_at_epoch_secs: row.get(9)?,
        completed_at_epoch_secs: row.get(10)?,
        error_json: row.get(11)?,
    })
}

pub(crate) fn calendar_sync_conflict_from_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<CalendarSyncConflict> {
    Ok(CalendarSyncConflict {
        id: parse_uuid_column(row, 0)?,
        account_id: parse_uuid_column(row, 1)?,
        provider: parse_calendar_sync_provider(&row.get::<_, String>(2)?)
            .map_err(|error| app_error_to_rusqlite_error(2, error))?,
        calendar_id: row.get(3)?,
        event_id: parse_uuid_column(row, 4)?,
        local_rev: row.get(5)?,
        remote_etag: row.get(6)?,
        remote_payload_json: row.get(7)?,
        detected_at_epoch_secs: row.get(8)?,
        resolved_at_epoch_secs: row.get(9)?,
        resolution: row.get(10)?,
    })
}

pub(crate) fn notification_preference_from_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<NotificationPreference> {
    let folder_key: String = row.get(1)?;
    Ok(NotificationPreference {
        account_id: parse_uuid_column(row, 0)?,
        folder_id: if folder_key.is_empty() {
            None
        } else {
            Some(uuid::Uuid::parse_str(&folder_key).map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    1,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })?)
        },
        mode: parse_notification_mode(&row.get::<_, String>(2)?)
            .map_err(|error| app_error_to_rusqlite_error(2, error))?,
        sound: sqlite_bool_from_i64(row.get::<_, i64>(3)?),
    })
}

pub(crate) fn do_not_disturb_schedule_from_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<DoNotDisturbSchedule> {
    Ok(DoNotDisturbSchedule {
        enabled: sqlite_bool_from_i64(row.get::<_, i64>(0)?),
        start_minute: i64_to_u16(row.get(1)?)
            .map_err(|error| app_error_to_rusqlite_error(1, error))?,
        end_minute: i64_to_u16(row.get(2)?)
            .map_err(|error| app_error_to_rusqlite_error(2, error))?,
        suppress_vip: sqlite_bool_from_i64(row.get::<_, i64>(3)?),
    })
}

pub(crate) fn crypto_key_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CryptoKeyRecord> {
    Ok(CryptoKeyRecord {
        id: parse_uuid_column(row, 0)?,
        account_id: parse_uuid_column(row, 1)?,
        identity_id: parse_optional_uuid_column(row, 2)?,
        contact_id: parse_optional_uuid_column(row, 3)?,
        email: row.get(4)?,
        kind: parse_crypto_key_kind(&row.get::<_, String>(5)?)
            .map_err(|error| app_error_to_rusqlite_error(5, error))?,
        fingerprint: row.get(6)?,
        display_name: row.get(7)?,
        not_before_epoch_secs: row.get(8)?,
        not_after_epoch_secs: row.get(9)?,
        can_sign: sqlite_bool_from_i64(row.get::<_, i64>(10)?),
        can_encrypt: sqlite_bool_from_i64(row.get::<_, i64>(11)?),
        has_private_key: sqlite_bool_from_i64(row.get::<_, i64>(12)?),
        trust_level: parse_crypto_trust_level(&row.get::<_, String>(13)?)
            .map_err(|error| app_error_to_rusqlite_error(13, error))?,
        public_material_ref: row.get(14)?,
        private_material_ref: row.get(15)?,
        rev: row.get(16)?,
    })
}

pub(crate) fn task_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TaskItem> {
    Ok(TaskItem {
        id: parse_uuid_column(row, 0)?,
        account_id: parse_uuid_column(row, 1)?,
        title: row.get(2)?,
        description: row.get(3)?,
        due_at_epoch_secs: row.get(4)?,
        reminder_at_epoch_secs: row.get(5)?,
        priority: parse_task_priority(&row.get::<_, String>(6)?)
            .map_err(|error| app_error_to_rusqlite_error(6, error))?,
        status: parse_task_status(&row.get::<_, String>(7)?)
            .map_err(|error| app_error_to_rusqlite_error(7, error))?,
        completed_at_epoch_secs: row.get(8)?,
        source_account_id: parse_optional_uuid_column(row, 9)?,
        source_message_id: parse_optional_uuid_column(row, 10)?,
        rev: row.get(11)?,
    })
}

pub(crate) fn outbox_operation_from_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<OutboxOperation> {
    Ok(OutboxOperation {
        id: parse_uuid_column(row, 0)?,
        account_id: parse_uuid_column(row, 1)?,
        kind: parse_outbox_operation_kind(&row.get::<_, String>(2)?)
            .map_err(|error| app_error_to_rusqlite_error(2, error))?,
        payload_json: row.get(3)?,
        status: parse_outbox_operation_status(&row.get::<_, String>(4)?)
            .map_err(|error| app_error_to_rusqlite_error(4, error))?,
        retry_count: i64_to_u32(row.get(5)?)
            .map_err(|error| app_error_to_rusqlite_error(5, error))?,
        last_error_json: row.get(6)?,
    })
}

pub(crate) fn scheduled_send_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ScheduledSend> {
    Ok(ScheduledSend {
        id: parse_uuid_column(row, 0)?,
        account_id: parse_uuid_column(row, 1)?,
        draft_message_id: parse_uuid_column(row, 2)?,
        scheduled_at_epoch_secs: row.get(3)?,
        status: parse_scheduled_send_status(&row.get::<_, String>(4)?)
            .map_err(|error| app_error_to_rusqlite_error(4, error))?,
        remote_message_id: row.get(5)?,
        last_error: row.get(6)?,
    })
}

pub(crate) fn imap_message_uid_from_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<ImapMessageUid> {
    Ok(ImapMessageUid {
        account_id: parse_uuid_column(row, 0)?,
        folder_id: parse_uuid_column(row, 1)?,
        message_id: parse_uuid_column(row, 2)?,
        uid_validity: i64_to_u64(row.get(3)?)
            .map_err(|error| app_error_to_rusqlite_error(3, error))?,
        uid: i64_to_u32(row.get(4)?).map_err(|error| app_error_to_rusqlite_error(4, error))?,
    })
}

pub(crate) fn jmap_message_mapping_from_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<JmapMessageMapping> {
    Ok(JmapMessageMapping {
        account_id: parse_uuid_column(row, 0)?,
        folder_id: parse_uuid_column(row, 1)?,
        message_id: parse_uuid_column(row, 2)?,
        email_id: row.get(3)?,
    })
}
