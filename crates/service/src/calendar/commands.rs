use super::*;

/// 新增或更新日历事件。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn calendar_event_upsert(
    request: CalendarEventUpsertRequestDto,
) -> Result<CalendarEventDto, String> {
    let event = request.into_event()?;
    with_db_write(move |store| {
        store.upsert_calendar_event(&event)?;
        Ok(CalendarEventDto::from_event(event))
    })
}

/// 列出日历事件。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn calendar_event_list(
    request: CalendarEventListRequestDto,
) -> Result<Vec<CalendarEventDto>, String> {
    let CalendarEventListRequestDto {
        account_id,
        range_start_epoch_secs,
        range_end_epoch_secs,
    } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    with_db_read(move |store| {
        Ok(store
            .list_calendar_events(account_id, range_start_epoch_secs, range_end_epoch_secs)?
            .into_iter()
            .map(CalendarEventDto::from_event)
            .collect())
    })
}

/// 删除日历事件。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn calendar_event_delete(request: CalendarEventIdRequestDto) -> Result<(), String> {
    let CalendarEventIdRequestDto { event_id } = request;
    let event_id = Uuid::parse_str(&event_id).map_err(|error| error.to_string())?;
    with_db_write(move |store| store.delete_calendar_event(event_id))
}

/// 日历提醒列表到期。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn calendar_reminders_due(
    request: CalendarReminderDueRequestDto,
) -> Result<Vec<CalendarReminderDto>, String> {
    let CalendarReminderDueRequestDto { now_epoch_secs } = request;
    with_db_read(move |store| {
        Ok(store
            .list_due_calendar_reminders(now_epoch_secs)?
            .iter()
            .map(CalendarReminderDto::from_reminder)
            .collect())
    })
}

/// 标记已触发日历提醒。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn calendar_reminder_mark_triggered(
    request: CalendarReminderIdRequestDto,
) -> Result<(), String> {
    let CalendarReminderIdRequestDto { reminder_id } = request;
    let reminder_id = Uuid::parse_str(&reminder_id).map_err(|error| error.to_string())?;
    with_db_write(move |store| store.mark_calendar_reminder_triggered(reminder_id))
}

/// 日历邀请预览请求参数。
#[derive(Debug, Deserialize)]
pub struct CalendarInvitePreviewRequest {
    /// 账户标识。
    pub account_id: Uuid,
    /// iCalendar。
    pub ics: String,
}

/// 预览日历邀请。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub fn calendar_invite_preview(
    request: CalendarInvitePreviewRequest,
) -> Result<CalendarEventDto, String> {
    crate::require_app_unlocked()?;
    with_db_read(move |store| {
        Ok(CalendarEventDto::from_event(
            store.preview_calendar_invite(request.account_id, &request.ics)?,
        ))
    })
}

/// 处理日历邀请。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn calendar_invite_handle(
    request: CalendarInviteHandleRequestDto,
) -> Result<CalendarInviteResultDto, String> {
    let CalendarInviteHandleRequestDto {
        account_id,
        ics,
        response,
    } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let response = parse_calendar_invite_response(&response)?;
    with_db_write(move |store| {
        Ok(CalendarInviteResultDto::from_result(
            store.handle_calendar_invite(account_id, &ics, response)?,
        ))
    })
}

/// 新增或更新日历同步状态。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn calendar_sync_state_upsert(
    request: CalendarSyncStateUpsertRequestDto,
) -> Result<CalendarSyncStateDto, String> {
    let state = request.into_state()?;
    with_db_write(move |store| {
        store.upsert_calendar_sync_state(&state)?;
        Ok(CalendarSyncStateDto::from_state(state))
    })
}

/// 读取日历同步状态。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn calendar_sync_state_get(
    request: CalendarSyncStateGetRequestDto,
) -> Result<CalendarSyncStateDto, String> {
    let CalendarSyncStateGetRequestDto {
        account_id,
        provider,
        calendar_id,
    } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let provider = parse_calendar_sync_provider(&provider)?;
    with_db_read(move |store| {
        Ok(CalendarSyncStateDto::from_state(
            store.calendar_sync_state(account_id, provider, &calendar_id)?,
        ))
    })
}

/// 入队日历同步操作。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn calendar_sync_operation_enqueue(
    request: CalendarSyncOperationEnqueueRequestDto,
) -> Result<CalendarSyncOperationDto, String> {
    let operation = request.into_operation()?;
    with_db_write(move |store| {
        store.enqueue_calendar_sync_operation(&operation)?;
        Ok(CalendarSyncOperationDto::from_operation(operation))
    })
}

/// 列出日历同步操作。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn calendar_sync_operation_list(
    request: CalendarSyncOperationListRequestDto,
) -> Result<Vec<CalendarSyncOperationDto>, String> {
    let CalendarSyncOperationListRequestDto { account_id, status } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let status = status
        .as_deref()
        .map(parse_calendar_sync_operation_status)
        .transpose()?;
    with_db_read(move |store| {
        Ok(store
            .list_calendar_sync_operations(account_id, status)?
            .into_iter()
            .map(CalendarSyncOperationDto::from_operation)
            .collect())
    })
}

/// 标记完成日历同步操作。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn calendar_sync_operation_mark_done(
    request: CalendarSyncOperationDoneRequestDto,
) -> Result<(), String> {
    let CalendarSyncOperationDoneRequestDto {
        operation_id,
        completed_at_epoch_secs,
    } = request;
    let operation_id = Uuid::parse_str(&operation_id).map_err(|error| error.to_string())?;
    with_db_write(move |store| {
        store.mark_calendar_sync_operation_done(operation_id, completed_at_epoch_secs)
    })
}

/// 记录日历同步冲突。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn calendar_sync_conflict_record(
    request: CalendarSyncConflictRecordRequestDto,
) -> Result<CalendarSyncConflictDto, String> {
    let conflict = request.into_conflict()?;
    with_db_write(move |store| {
        store.record_calendar_sync_conflict(&conflict)?;
        Ok(CalendarSyncConflictDto::from_conflict(conflict))
    })
}

/// 列出日历同步冲突。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn calendar_sync_conflict_list(
    request: CalendarSyncConflictListRequestDto,
) -> Result<Vec<CalendarSyncConflictDto>, String> {
    let CalendarSyncConflictListRequestDto {
        account_id,
        include_resolved,
    } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    with_db_read(move |store| {
        Ok(store
            .list_calendar_sync_conflicts(account_id, include_resolved.unwrap_or(false))?
            .into_iter()
            .map(CalendarSyncConflictDto::from_conflict)
            .collect())
    })
}

/// 处理日历同步冲突。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub fn calendar_sync_conflict_resolve(
    request: CalendarSyncConflictResolveRequestDto,
) -> Result<(), String> {
    let CalendarSyncConflictResolveRequestDto {
        conflict_id,
        resolution,
        resolved_at_epoch_secs,
    } = request;
    let conflict_id = Uuid::parse_str(&conflict_id).map_err(|error| error.to_string())?;
    with_db_write(move |store| {
        store.resolve_calendar_sync_conflict(conflict_id, &resolution, resolved_at_epoch_secs)
    })
}
