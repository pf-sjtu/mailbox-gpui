use crate::*;

impl MailboxStore {
    /// 新增或更新日历事件。
    ///
    /// # Errors
    ///
    /// 当时间区间非法或数据库写入失败时返回错误。
    pub fn upsert_calendar_event(&self, event: &CalendarEvent) -> AppResult<()> {
        validate_calendar_event(event)?;
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        tx.execute(
            "
            INSERT INTO calendar_events (
                id, account_id, title, start_epoch_secs, end_epoch_secs, all_day,
                timezone, location, description, rrule, rev
            )
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
            ON CONFLICT(id) DO UPDATE SET
                account_id = excluded.account_id,
                title = excluded.title,
                start_epoch_secs = excluded.start_epoch_secs,
                end_epoch_secs = excluded.end_epoch_secs,
                all_day = excluded.all_day,
                timezone = excluded.timezone,
                location = excluded.location,
                description = excluded.description,
                rrule = excluded.rrule,
                rev = calendar_events.rev + 1,
                updated_at = CURRENT_TIMESTAMP
            ",
            (
                event.id.to_string(),
                event.account_id.to_string(),
                event.title.trim(),
                event.start_epoch_secs,
                event.end_epoch_secs,
                sqlite_bool(event.all_day),
                event.timezone.as_str(),
                event.location.as_deref(),
                event.description.as_deref(),
                event.rrule.as_deref(),
                event.rev,
            ),
        )
        .map_err(|error| storage_error(&error))?;
        tx.execute(
            "DELETE FROM calendar_event_attendees WHERE event_id = ?1",
            [event.id.to_string()],
        )
        .map_err(|error| storage_error(&error))?;
        tx.execute(
            "DELETE FROM calendar_reminders WHERE event_id = ?1",
            [event.id.to_string()],
        )
        .map_err(|error| storage_error(&error))?;
        for attendee in &event.attendees {
            tx.execute(
                "
                INSERT OR IGNORE INTO calendar_event_attendees (event_id, display_name, address)
                VALUES (?1, ?2, ?3)
                ",
                (
                    event.id.to_string(),
                    attendee.display_name.as_deref(),
                    attendee.address.as_str(),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        }
        for reminder in &event.reminders {
            tx.execute(
                "
                INSERT INTO calendar_reminders (id, event_id, offset_minutes, method, triggered)
                VALUES (?1, ?2, ?3, ?4, ?5)
                ",
                (
                    reminder.id.to_string(),
                    event.id.to_string(),
                    i64::from(reminder.offset_minutes),
                    reminder.method.as_str(),
                    sqlite_bool(reminder.triggered),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        }
        tx.commit().map_err(|error| storage_error(&error))
    }

    /// 按时间窗口列出日历事件。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn list_calendar_events(
        &self,
        account_id: mailbox_core::AccountId,
        range_start_epoch_secs: i64,
        range_end_epoch_secs: i64,
    ) -> AppResult<Vec<CalendarEvent>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT id, account_id, title, start_epoch_secs, end_epoch_secs,
                    all_day, timezone, location, description, rrule, rev
                FROM calendar_events
                WHERE account_id = ?1
                    AND start_epoch_secs < ?3
                    AND end_epoch_secs > ?2
                ORDER BY start_epoch_secs, end_epoch_secs, title COLLATE NOCASE
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map(
                (
                    account_id.to_string(),
                    range_start_epoch_secs,
                    range_end_epoch_secs,
                ),
                calendar_event_from_row,
            )
            .map_err(|error| storage_error(&error))?;
        let mut events = Vec::new();
        for row in rows {
            events.push(self.calendar_event_children(row.map_err(|error| storage_error(&error))?)?);
        }
        Ok(events)
    }

    /// 删除日历事件。
    ///
    /// # Errors
    ///
    /// 当事件不存在或删除失败时返回错误。
    pub fn delete_calendar_event(&self, event_id: mailbox_core::CalendarEventId) -> AppResult<()> {
        let affected = self
            .conn
            .execute(
                "DELETE FROM calendar_events WHERE id = ?1",
                [event_id.to_string()],
            )
            .map_err(|error| storage_error(&error))?;
        if affected == 0 {
            return Err(calendar_event_not_found(event_id));
        }
        Ok(())
    }

    /// 列出到期且未触发的日历提醒。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn list_due_calendar_reminders(
        &self,
        now_epoch_secs: i64,
    ) -> AppResult<Vec<CalendarReminder>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT calendar_reminders.id, calendar_reminders.event_id,
                    calendar_reminders.offset_minutes, calendar_reminders.method,
                    calendar_reminders.triggered
                FROM calendar_reminders
                JOIN calendar_events ON calendar_events.id = calendar_reminders.event_id
                WHERE calendar_reminders.triggered = 0
                    AND calendar_events.start_epoch_secs
                        + (calendar_reminders.offset_minutes * 60) <= ?1
                ORDER BY calendar_events.start_epoch_secs
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([now_epoch_secs], calendar_reminder_from_row)
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 将日历提醒标记为已触发。
    ///
    /// # Errors
    ///
    /// 当提醒不存在或更新失败时返回错误。
    pub fn mark_calendar_reminder_triggered(
        &self,
        reminder_id: mailbox_core::CalendarReminderId,
    ) -> AppResult<()> {
        let affected = self
            .conn
            .execute(
                "UPDATE calendar_reminders SET triggered = 1 WHERE id = ?1",
                [reminder_id.to_string()],
            )
            .map_err(|error| storage_error(&error))?;
        if affected == 0 {
            return Err(calendar_reminder_not_found(reminder_id));
        }
        Ok(())
    }

    /// 只读预览可处理的 UTC 会议邀请。
    ///
    /// # Errors
    /// 当输入超出预览预算、邀请不可识别，或不是会议请求时返回错误。
    pub fn preview_calendar_invite(
        &self,
        account_id: mailbox_core::AccountId,
        ics: &str,
    ) -> AppResult<CalendarEvent> {
        if ics.len() > 256 * 1024 {
            return Err(AppError::validation(
                "ICAL_TOO_LARGE",
                "会议邀请超过预览上限",
            ));
        }
        let (method, event) = parse_icalendar_invite(account_id, ics)?;
        if method != "REQUEST" {
            return Err(AppError::validation(
                "ICAL_METHOD_UNSUPPORTED",
                "此日历附件不是可响应的会议邀请",
            ));
        }
        Ok(event)
    }

    /// 处理 iCalendar 会议邀请。
    ///
    /// # Errors
    ///
    /// 当邀请无法解析或事件写入失败时返回错误。
    pub fn handle_calendar_invite(
        &self,
        account_id: mailbox_core::AccountId,
        ics: &str,
        response: CalendarInviteResponse,
    ) -> AppResult<CalendarInviteResult> {
        let (method, event) = parse_icalendar_invite(account_id, ics)?;
        let mut event_id = None;
        if response != CalendarInviteResponse::Declined && method == "REQUEST" {
            self.upsert_calendar_event(&event)?;
            event_id = Some(event.id);
        }
        Ok(CalendarInviteResult {
            method,
            partstat: response.partstat().to_owned(),
            event_id,
            rsvp_reply_required: true,
        })
    }

    pub(crate) fn calendar_event_children(
        &self,
        mut event: CalendarEvent,
    ) -> AppResult<CalendarEvent> {
        event.attendees = self.calendar_event_attendees(event.id)?;
        event.reminders = self.calendar_event_reminders(event.id)?;
        Ok(event)
    }

    pub(crate) fn calendar_event_attendees(
        &self,
        event_id: mailbox_core::CalendarEventId,
    ) -> AppResult<Vec<mailbox_core::EmailAddress>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT display_name, address
                FROM calendar_event_attendees
                WHERE event_id = ?1
                ORDER BY address COLLATE NOCASE
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([event_id.to_string()], |row| {
                Ok(mailbox_core::EmailAddress {
                    display_name: row.get(0)?,
                    address: row.get(1)?,
                })
            })
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    pub(crate) fn calendar_event_reminders(
        &self,
        event_id: mailbox_core::CalendarEventId,
    ) -> AppResult<Vec<CalendarReminder>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT id, event_id, offset_minutes, method, triggered
                FROM calendar_reminders
                WHERE event_id = ?1
                ORDER BY offset_minutes
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([event_id.to_string()], calendar_reminder_from_row)
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }
}
