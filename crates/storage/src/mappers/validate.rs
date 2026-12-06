use super::*;

pub(crate) fn non_empty(value: Option<&str>) -> Option<&str> {
    value.filter(|text| !text.trim().is_empty())
}

pub(crate) fn validate_contact_record(record: &ContactRecord) -> AppResult<()> {
    if record.contact.display_name.trim().is_empty()
        && record.emails.is_empty()
        && record.phones.is_empty()
    {
        return Err(AppError::validation(
            "CONTACT_REQUIRES_NAME_OR_ADDRESS",
            "contact requires display name, email, or phone",
        ));
    }
    for email in &record.emails {
        validate_contact_email(&email.address)?;
    }
    Ok(())
}

pub(crate) fn validate_contact_group(group: &ContactGroup) -> AppResult<()> {
    if group.name.trim().is_empty() {
        return Err(AppError::validation(
            "CONTACT_GROUP_NAME_REQUIRED",
            "contact group requires a name",
        ));
    }
    Ok(())
}

pub(crate) fn validate_calendar_event(event: &CalendarEvent) -> AppResult<()> {
    if event.title.trim().is_empty() {
        return Err(AppError::validation(
            "CALENDAR_EVENT_TITLE_REQUIRED",
            "calendar event requires a title",
        ));
    }
    if event.end_epoch_secs < event.start_epoch_secs {
        return Err(AppError::validation(
            "CALENDAR_EVENT_TIME_RANGE_INVALID",
            "calendar event end must be greater than or equal to start",
        ));
    }
    if event.timezone.trim().is_empty() {
        return Err(AppError::validation(
            "CALENDAR_EVENT_TIMEZONE_REQUIRED",
            "calendar event requires a timezone",
        ));
    }
    Ok(())
}

pub(crate) fn validate_calendar_id(calendar_id: &str) -> AppResult<()> {
    if calendar_id.trim().is_empty() {
        return Err(AppError::validation(
            "CALENDAR_SYNC_CALENDAR_ID_REQUIRED",
            "calendar sync requires a calendar id",
        ));
    }
    Ok(())
}

pub(crate) fn validate_task(task: &TaskItem) -> AppResult<()> {
    if task.title.trim().is_empty() {
        return Err(AppError::validation(
            "TASK_TITLE_REQUIRED",
            "task requires a title",
        ));
    }
    Ok(())
}

pub(crate) fn task_select_sql(where_clause: &str) -> String {
    format!(
        "
        SELECT id, account_id, title, description, due_at_epoch_secs,
            reminder_at_epoch_secs, priority, status, completed_at_epoch_secs,
            source_account_id, source_message_id, rev
        FROM tasks
        {where_clause}
        "
    )
}

pub(crate) fn notification_sender(sender: &EmailAddress) -> String {
    sender
        .display_name
        .as_deref()
        .filter(|display_name| !display_name.trim().is_empty())
        .unwrap_or(&sender.address)
        .to_owned()
}

pub(crate) fn notification_subject(subject: &str, max_subject_chars: usize) -> String {
    let trimmed = subject.trim();
    if trimmed.is_empty() {
        return "(无主题)".to_owned();
    }
    let char_count = trimmed.chars().count();
    if max_subject_chars == 0 || char_count <= max_subject_chars {
        return trimmed.to_owned();
    }
    let keep = max_subject_chars.saturating_sub(1);
    let mut shortened: String = trimmed.chars().take(keep).collect();
    shortened.push_str("...");
    shortened
}

/// Toast 摘要截断；空白返回空串（前端可省略该行）。
pub(crate) fn notification_snippet(snippet: &str, max_chars: usize) -> String {
    let trimmed = snippet.split_whitespace().collect::<Vec<_>>().join(" ");
    if trimmed.is_empty() {
        return String::new();
    }
    let char_count = trimmed.chars().count();
    if max_chars == 0 || char_count <= max_chars {
        return trimmed;
    }
    let keep = max_chars.saturating_sub(1);
    let mut shortened: String = trimmed.chars().take(keep).collect();
    shortened.push('…');
    shortened
}

pub(crate) fn notification_action_json(
    account_id: mailbox_core::AccountId,
    folder_id: mailbox_core::FolderId,
    message_id: mailbox_core::MessageId,
) -> String {
    format!(
        "{{\"action\":\"open_message\",\"account_id\":\"{account_id}\",\"folder_id\":\"{folder_id}\",\"message_id\":\"{message_id}\"}}"
    )
}

pub(crate) fn notification_folder_key(folder_id: Option<mailbox_core::FolderId>) -> String {
    folder_id.map_or_else(String::new, |id| id.to_string())
}

pub(crate) fn default_notification_preference(
    account_id: mailbox_core::AccountId,
    folder_id: Option<mailbox_core::FolderId>,
) -> NotificationPreference {
    NotificationPreference {
        account_id,
        folder_id,
        mode: NotificationMode::Banner,
        sound: true,
    }
}

pub(crate) fn default_do_not_disturb_schedule() -> DoNotDisturbSchedule {
    DoNotDisturbSchedule {
        enabled: false,
        start_minute: 22 * 60,
        end_minute: 7 * 60,
        suppress_vip: false,
    }
}

pub(crate) fn validate_do_not_disturb_schedule(schedule: &DoNotDisturbSchedule) -> AppResult<()> {
    if schedule.start_minute > 24 * 60 || schedule.end_minute > 24 * 60 {
        return Err(AppError::validation(
            "DND_MINUTE_OUT_OF_RANGE",
            "do-not-disturb minutes must be in 0..=1440",
        ));
    }
    Ok(())
}

pub(crate) fn validate_crypto_key(key: &CryptoKeyRecord) -> AppResult<()> {
    normalize_contact_email(&key.email)?;
    if key.fingerprint.trim().is_empty() {
        return Err(AppError::validation(
            "CRYPTO_KEY_FINGERPRINT_REQUIRED",
            "crypto key fingerprint is required",
        ));
    }
    if !key.can_sign && !key.can_encrypt {
        return Err(AppError::validation(
            "CRYPTO_KEY_USAGE_REQUIRED",
            "crypto key must be usable for signing or encryption",
        ));
    }
    if key.has_private_key && key.private_material_ref.is_none() {
        return Err(AppError::validation(
            "CRYPTO_PRIVATE_KEY_REF_REQUIRED",
            "private crypto key metadata must reference private material",
        ));
    }
    Ok(())
}
