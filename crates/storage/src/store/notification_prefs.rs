use crate::*;

impl MailboxStore {
    /// 新增或更新账户/文件夹通知偏好。
    ///
    /// # Errors
    ///
    /// 当账户不存在、文件夹跨账户或写入失败时返回错误。
    pub fn upsert_notification_preference(
        &self,
        preference: &NotificationPreference,
    ) -> AppResult<()> {
        if let Some(folder_id) = preference.folder_id {
            let folder = self.folder_by_id(folder_id)?;
            if folder.account_id != preference.account_id {
                return Err(AppError::validation(
                    "NOTIFICATION_FOLDER_ACCOUNT_MISMATCH",
                    "notification folder preference must belong to the same account",
                ));
            }
        }
        self.conn
            .execute(
                "
                INSERT INTO notification_preferences (account_id, folder_id, mode, sound)
                VALUES (?1, ?2, ?3, ?4)
                ON CONFLICT(account_id, folder_id) DO UPDATE SET
                    mode = excluded.mode,
                    sound = excluded.sound,
                    updated_at = CURRENT_TIMESTAMP
                ",
                (
                    preference.account_id.to_string(),
                    notification_folder_key(preference.folder_id),
                    preference.mode.as_str(),
                    sqlite_bool(preference.sound),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 列出账户通知偏好。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn list_notification_preferences(
        &self,
        account_id: mailbox_core::AccountId,
    ) -> AppResult<Vec<NotificationPreference>> {
        let mut statement = self
            .conn
            .prepare(
                "
                SELECT account_id, folder_id, mode, sound
                FROM notification_preferences
                WHERE account_id = ?1
                ORDER BY folder_id != '', folder_id
                ",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([account_id.to_string()], notification_preference_from_row)
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 读取账户/文件夹生效通知偏好。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn effective_notification_preference(
        &self,
        account_id: mailbox_core::AccountId,
        folder_id: Option<mailbox_core::FolderId>,
    ) -> AppResult<NotificationPreference> {
        if let Some(folder_id) = folder_id
            && let Some(preference) = self.notification_preference(account_id, Some(folder_id))?
        {
            return Ok(preference);
        }
        Ok(self
            .notification_preference(account_id, None)?
            .unwrap_or_else(|| default_notification_preference(account_id, folder_id)))
    }

    /// 清除账户/文件夹通知偏好。
    ///
    /// # Errors
    ///
    /// 当删除失败时返回错误。
    pub fn clear_notification_preference(
        &self,
        account_id: mailbox_core::AccountId,
        folder_id: Option<mailbox_core::FolderId>,
    ) -> AppResult<()> {
        self.conn
            .execute(
                "
                DELETE FROM notification_preferences
                WHERE account_id = ?1 AND folder_id = ?2
                ",
                (account_id.to_string(), notification_folder_key(folder_id)),
            )
            .map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 新增或更新全局免打扰时段。
    ///
    /// # Errors
    ///
    /// 当分钟范围非法或写入失败时返回错误。
    pub fn upsert_do_not_disturb_schedule(&self, schedule: &DoNotDisturbSchedule) -> AppResult<()> {
        validate_do_not_disturb_schedule(schedule)?;
        self.conn
            .execute(
                "
                INSERT INTO do_not_disturb_schedule (
                    id, enabled, start_minute, end_minute, suppress_vip
                )
                VALUES ('global', ?1, ?2, ?3, ?4)
                ON CONFLICT(id) DO UPDATE SET
                    enabled = excluded.enabled,
                    start_minute = excluded.start_minute,
                    end_minute = excluded.end_minute,
                    suppress_vip = excluded.suppress_vip,
                    updated_at = CURRENT_TIMESTAMP
                ",
                (
                    sqlite_bool(schedule.enabled),
                    i64::from(schedule.start_minute),
                    i64::from(schedule.end_minute),
                    sqlite_bool(schedule.suppress_vip),
                ),
            )
            .map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 读取全局免打扰时段；未配置时默认关闭。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn do_not_disturb_schedule(&self) -> AppResult<DoNotDisturbSchedule> {
        self.conn
            .query_row(
                "
                SELECT enabled, start_minute, end_minute, suppress_vip
                FROM do_not_disturb_schedule
                WHERE id = 'global'
                ",
                [],
                do_not_disturb_schedule_from_row,
            )
            .or_else(|error| match error {
                rusqlite::Error::QueryReturnedNoRows => Ok(default_do_not_disturb_schedule()),
                other => Err(storage_error(&other)),
            })
    }

    /// 判断当前本地分钟是否被免打扰抑制。
    ///
    /// # Errors
    ///
    /// 当查询失败或分钟非法时返回错误。
    pub fn do_not_disturb_active_at(&self, minute_of_day: u16, is_vip: bool) -> AppResult<bool> {
        if minute_of_day > 24 * 60 {
            return Err(AppError::validation(
                "DND_MINUTE_OUT_OF_RANGE",
                "minute of day must be in 0..=1440",
            ));
        }
        Ok(self
            .do_not_disturb_schedule()?
            .is_active_at(minute_of_day, is_vip))
    }

    pub(crate) fn notification_preference(
        &self,
        account_id: mailbox_core::AccountId,
        folder_id: Option<mailbox_core::FolderId>,
    ) -> AppResult<Option<NotificationPreference>> {
        self.conn
            .query_row(
                "
                SELECT account_id, folder_id, mode, sound
                FROM notification_preferences
                WHERE account_id = ?1 AND folder_id = ?2
                ",
                (account_id.to_string(), notification_folder_key(folder_id)),
                notification_preference_from_row,
            )
            .map(Some)
            .or_else(|error| match error {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(storage_error(&other)),
            })
    }
}
