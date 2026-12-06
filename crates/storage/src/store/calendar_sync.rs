use crate::*;

impl MailboxStore {
    /// 新增或更新服务端日历同步游标。
    ///
    /// # Errors
    ///
    /// 当账户不存在或写入失败时返回错误。
    pub fn upsert_calendar_sync_state(&self, state: &CalendarSyncState) -> AppResult<()> {
        validate_calendar_id(&state.calendar_id)?;
        self.conn
            .execute(
                "
                INSERT INTO calendar_sync_states (
                    account_id, provider, calendar_id, cursor, ctag, delta_token,
                    last_synced_at_epoch_secs, last_error_json
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                ON CONFLICT(account_id, provider, calendar_id) DO UPDATE SET
                    cursor = excluded.cursor,
                    ctag = excluded.ctag,
                    delta_token = excluded.delta_token,
                    last_synced_at_epoch_secs = excluded.last_synced_at_epoch_secs,
                    last_error_json = excluded.last_error_json,
                    updated_at = CURRENT_TIMESTAMP
                ",
                (
                    state.account_id.to_string(),
                    state.provider.as_str(),
                    state.calendar_id.trim(),
                    state.cursor.as_deref(),
                    state.ctag.as_deref(),
                    state.delta_token.as_deref(),
                    state.last_synced_at_epoch_secs,
                    state.last_error_json.as_deref(),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 读取服务端日历同步游标。
    ///
    /// # Errors
    ///
    /// 当游标不存在或查询失败时返回错误。
    pub fn calendar_sync_state(
        &self,
        account_id: mailbox_core::AccountId,
        provider: CalendarSyncProviderKind,
        calendar_id: &str,
    ) -> AppResult<CalendarSyncState> {
        self.conn
            .query_row(
                "
                SELECT account_id, provider, calendar_id, cursor, ctag, delta_token,
                    last_synced_at_epoch_secs, last_error_json
                FROM calendar_sync_states
                WHERE account_id = ?1 AND provider = ?2 AND calendar_id = ?3
                ",
                (account_id.to_string(), provider.as_str(), calendar_id),
                calendar_sync_state_from_row,
            )
            .map_err(|error| match error {
                rusqlite::Error::QueryReturnedNoRows => {
                    calendar_sync_state_not_found(account_id, provider, calendar_id)
                }
                other => storage_error(&other),
            })
    }

    /// 将本地日历变更加入服务端同步队列。
    ///
    /// # Errors
    ///
    /// 当账户不存在、字段非法或写入失败时返回错误。
    pub fn enqueue_calendar_sync_operation(
        &self,
        operation: &CalendarSyncOperation,
    ) -> AppResult<()> {
        validate_calendar_id(&operation.calendar_id)?;
        self.conn
            .execute(
                "
                INSERT INTO calendar_sync_operations (
                    id, account_id, provider, calendar_id, event_id, op_kind, status,
                    payload_json, remote_etag, created_at_epoch_secs,
                    completed_at_epoch_secs, error_json
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                ON CONFLICT(id) DO UPDATE SET
                    status = excluded.status,
                    payload_json = excluded.payload_json,
                    remote_etag = excluded.remote_etag,
                    completed_at_epoch_secs = excluded.completed_at_epoch_secs,
                    error_json = excluded.error_json,
                    updated_at = CURRENT_TIMESTAMP
                ",
                (
                    operation.id.to_string(),
                    operation.account_id.to_string(),
                    operation.provider.as_str(),
                    operation.calendar_id.trim(),
                    operation.event_id.map(|id| id.to_string()),
                    operation.kind.as_str(),
                    operation.status.as_str(),
                    operation.payload_json.as_deref(),
                    operation.remote_etag.as_deref(),
                    operation.created_at_epoch_secs,
                    operation.completed_at_epoch_secs,
                    operation.error_json.as_deref(),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 列出日历同步操作。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn list_calendar_sync_operations(
        &self,
        account_id: mailbox_core::AccountId,
        status: Option<CalendarSyncOperationStatus>,
    ) -> AppResult<Vec<CalendarSyncOperation>> {
        let mut sql = String::from(
            "
            SELECT id, account_id, provider, calendar_id, event_id, op_kind, status,
                payload_json, remote_etag, created_at_epoch_secs,
                completed_at_epoch_secs, error_json
            FROM calendar_sync_operations
            WHERE account_id = ?1
            ",
        );
        if status.is_some() {
            sql.push_str(" AND status = ?2");
        }
        sql.push_str(" ORDER BY created_at_epoch_secs, rowid");
        let mut statement = self
            .conn
            .prepare(&sql)
            .map_err(|error| storage_error(&error))?;
        let rows = if let Some(status) = status {
            statement
                .query_map(
                    (account_id.to_string(), status.as_str()),
                    calendar_sync_operation_from_row,
                )
                .map_err(|error| storage_error(&error))?
        } else {
            statement
                .query_map([account_id.to_string()], calendar_sync_operation_from_row)
                .map_err(|error| storage_error(&error))?
        };
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 标记日历同步操作完成。
    ///
    /// # Errors
    ///
    /// 当操作不存在或写入失败时返回错误。
    pub fn mark_calendar_sync_operation_done(
        &self,
        operation_id: mailbox_core::CalendarSyncOperationId,
        completed_at_epoch_secs: i64,
    ) -> AppResult<()> {
        let affected = self
            .conn
            .execute(
                "
                UPDATE calendar_sync_operations
                SET status = 'done',
                    completed_at_epoch_secs = ?1,
                    error_json = NULL,
                    updated_at = CURRENT_TIMESTAMP
                WHERE id = ?2
                ",
                (completed_at_epoch_secs, operation_id.to_string()),
            )
            .map_err(|error| storage_error(&error))?;
        if affected == 0 {
            return Err(calendar_sync_operation_not_found(operation_id));
        }
        Ok(())
    }

    /// 记录本地与远端同时变更的日历冲突。
    ///
    /// # Errors
    ///
    /// 当账户不存在、字段非法或写入失败时返回错误。
    pub fn record_calendar_sync_conflict(&self, conflict: &CalendarSyncConflict) -> AppResult<()> {
        validate_calendar_id(&conflict.calendar_id)?;
        if conflict.remote_payload_json.trim().is_empty() {
            return Err(AppError::validation(
                "CALENDAR_SYNC_CONFLICT_PAYLOAD_REQUIRED",
                "calendar sync conflict requires remote payload",
            ));
        }
        self.conn
            .execute(
                "
                INSERT INTO calendar_sync_conflicts (
                    id, account_id, provider, calendar_id, event_id, local_rev,
                    remote_etag, remote_payload_json, detected_at_epoch_secs,
                    resolved_at_epoch_secs, resolution
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                ON CONFLICT(id) DO UPDATE SET
                    local_rev = excluded.local_rev,
                    remote_etag = excluded.remote_etag,
                    remote_payload_json = excluded.remote_payload_json,
                    resolved_at_epoch_secs = excluded.resolved_at_epoch_secs,
                    resolution = excluded.resolution,
                    updated_at = CURRENT_TIMESTAMP
                ",
                (
                    conflict.id.to_string(),
                    conflict.account_id.to_string(),
                    conflict.provider.as_str(),
                    conflict.calendar_id.trim(),
                    conflict.event_id.to_string(),
                    conflict.local_rev,
                    conflict.remote_etag.as_deref(),
                    conflict.remote_payload_json.as_str(),
                    conflict.detected_at_epoch_secs,
                    conflict.resolved_at_epoch_secs,
                    conflict.resolution.as_deref(),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 列出日历同步冲突。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn list_calendar_sync_conflicts(
        &self,
        account_id: mailbox_core::AccountId,
        include_resolved: bool,
    ) -> AppResult<Vec<CalendarSyncConflict>> {
        let mut sql = String::from(
            "
            SELECT id, account_id, provider, calendar_id, event_id, local_rev,
                remote_etag, remote_payload_json, detected_at_epoch_secs,
                resolved_at_epoch_secs, resolution
            FROM calendar_sync_conflicts
            WHERE account_id = ?1
            ",
        );
        if !include_resolved {
            sql.push_str(" AND resolved_at_epoch_secs IS NULL");
        }
        sql.push_str(" ORDER BY detected_at_epoch_secs, rowid");
        let mut statement = self
            .conn
            .prepare(&sql)
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([account_id.to_string()], calendar_sync_conflict_from_row)
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 标记日历同步冲突已解决。
    ///
    /// # Errors
    ///
    /// 当冲突不存在、策略为空或写入失败时返回错误。
    pub fn resolve_calendar_sync_conflict(
        &self,
        conflict_id: mailbox_core::CalendarSyncConflictId,
        resolution: &str,
        resolved_at_epoch_secs: i64,
    ) -> AppResult<()> {
        let resolution = resolution.trim();
        if resolution.is_empty() {
            return Err(AppError::validation(
                "CALENDAR_SYNC_CONFLICT_RESOLUTION_REQUIRED",
                "calendar sync conflict resolution is required",
            ));
        }
        let affected = self
            .conn
            .execute(
                "
                UPDATE calendar_sync_conflicts
                SET resolution = ?1,
                    resolved_at_epoch_secs = ?2,
                    updated_at = CURRENT_TIMESTAMP
                WHERE id = ?3
                ",
                (resolution, resolved_at_epoch_secs, conflict_id.to_string()),
            )
            .map_err(|error| storage_error(&error))?;
        if affected == 0 {
            return Err(calendar_sync_conflict_not_found(conflict_id));
        }
        Ok(())
    }
}
