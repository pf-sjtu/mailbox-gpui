use crate::*;
use std::collections::HashSet;

type SenderKey = (String, String);

struct Context {
    message_account: Option<mailbox_core::AccountId>,
    message_folder: Option<uuid::Uuid>,
    seen: Option<bool>,
    sender: Option<String>,
    folder_name: Option<String>,
    folder_path: Option<String>,
    special_use: Option<String>,
    mode: NotificationMode,
    sound: bool,
    delivered: bool,
}

impl Context {
    fn action(
        &self,
        folder: mailbox_core::FolderId,
        system_enabled: bool,
    ) -> AppResult<NotificationDispatchAction> {
        use NotificationDispatchAction::{Banner, CountOnly, Suppress};

        let reason = if self.delivered {
            Some("ALREADY_DELIVERED")
        } else if !system_enabled {
            Some("SYSTEM_DISABLED")
        } else if self.mode == NotificationMode::Off {
            Some("PREFERENCE_OFF")
        } else if self.seen.is_none() {
            Some("MESSAGE_MISSING")
        } else if self.seen == Some(true) {
            Some("MESSAGE_ALREADY_READ")
        } else if self.message_folder != Some(folder) {
            Some("MESSAGE_MOVED")
        } else if !self.is_inbox()? {
            Some("NOT_INBOX")
        } else {
            None
        };

        Ok(match reason {
            Some(reason) => Suppress(reason),
            None if self.mode == NotificationMode::CountOnly => CountOnly,
            None => Banner { sound: self.sound },
        })
    }

    fn is_inbox(&self) -> AppResult<bool> {
        let (Some(name), Some(path)) = (&self.folder_name, &self.folder_path) else {
            return Ok(false);
        };
        Ok(parse_special_use(self.special_use.clone())?
            .or_else(|| mailbox_core::infer_special_use(name, path, []))
            == Some(SpecialUse::Inbox))
    }
}

impl MailboxStore {
    /// 在投递前确认 intent、当前邮件与本地通知策略。`None` 表示 intent 已退出队列。
    ///
    /// # Errors
    ///
    /// 查询失败时返回错误。
    pub fn refresh_notification_dispatch_action(
        &self,
        commit_id: &str,
        message_id: mailbox_core::MessageId,
        planned: NotificationDispatchAction,
        minute_of_day: u16,
    ) -> AppResult<Option<NotificationDispatchAction>> {
        validate_dispatch_minute(minute_of_day)?;
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        let current = tx
            .prepare_cached(
                "SELECT m.account_id, m.folder_id, m.seen, m.from_address,
                    f.name, f.path, f.special_use,
                    COALESCE(folder.mode, account.mode, 'banner'),
                    COALESCE(folder.sound, account.sound, 1),
                    d.message_id IS NOT NULL, i.folder_id,
                    dnd.enabled, dnd.start_minute, dnd.end_minute, dnd.suppress_vip
             FROM notification_intents i
             LEFT JOIN messages m ON m.id = i.message_id
             LEFT JOIN folders f ON f.id = m.folder_id
             LEFT JOIN notification_preferences folder
               ON folder.account_id = i.account_id AND folder.folder_id = i.folder_id
             LEFT JOIN notification_preferences account
               ON account.account_id = i.account_id AND account.folder_id = ''
             LEFT JOIN mail_notification_deliveries d
               ON d.account_id = i.account_id AND d.message_id = i.message_id
             LEFT JOIN do_not_disturb_schedule dnd ON dnd.id = 'global'
             WHERE i.commit_id = ?1 AND i.message_id = ?2 AND i.status = 'pending'",
            )
            .map_err(|error| storage_error(&error))?
            .query_row((commit_id, message_id.to_string()), |row| {
                let schedule = if let Some(enabled) = row.get::<_, Option<bool>>(11)? {
                    DoNotDisturbSchedule {
                        enabled,
                        start_minute: row.get(12)?,
                        end_minute: row.get(13)?,
                        suppress_vip: row.get(14)?,
                    }
                } else {
                    default_do_not_disturb_schedule()
                };
                Ok((
                    dispatch_context_from_row(row)?,
                    parse_uuid_column(row, 10)?,
                    schedule,
                ))
            })
            .optional()
            .map_err(|error| storage_error(&error))?;
        let action = current
            .map(|(context, folder, schedule)| {
                use NotificationDispatchAction::Suppress;
                if matches!(planned, Suppress(_)) {
                    return Ok(planned);
                }
                let action = context.action(folder, true)?;
                if matches!(action, Suppress(_)) || !schedule.is_active_at(minute_of_day, false) {
                    return Ok(action);
                }
                if !schedule.suppress_vip
                    && let (Some(account), Some(sender)) = (context.message_account, context.sender)
                    && self.sender_is_vip(account, &sender)?
                {
                    return Ok(action);
                }
                Ok(Suppress("DO_NOT_DISTURB"))
            })
            .transpose()?;
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(action)
    }

    /// 读取一批已到期的通知及同快照的策略判断。无系统投递或写入副作用。
    ///
    /// # Errors
    ///
    /// 查询失败、时间范围非法或已存偏好无效时返回错误。
    pub fn pending_notification_dispatch_batch(
        &self,
        limit: u32,
        minute_of_day: u16,
        system_enabled: bool,
    ) -> AppResult<Vec<(NotificationIntent, NotificationDispatchAction)>> {
        validate_dispatch_minute(minute_of_day)?;
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        let intents = self.list_pending_notification_intents(limit)?;
        if intents.is_empty() {
            tx.commit().map_err(|error| storage_error(&error))?;
            return Ok(Vec::new());
        }

        let contexts = self.dispatch_contexts(&intents)?;
        let mut entries = intents
            .into_iter()
            .zip(contexts)
            .map(|(intent, context)| {
                let action = context.action(intent.notification.folder_id, system_enabled)?;
                Ok((intent, action, context))
            })
            .collect::<AppResult<Vec<_>>>()?;

        if entries
            .iter()
            .any(|(_, action, _)| !matches!(action, NotificationDispatchAction::Suppress(_)))
        {
            let schedule = self.do_not_disturb_schedule()?;
            if schedule.is_active_at(minute_of_day, false) {
                let keys = entries
                    .iter_mut()
                    .map(|(_, action, context)| {
                        if schedule.suppress_vip
                            || matches!(action, NotificationDispatchAction::Suppress(_))
                        {
                            return None;
                        }
                        let address = context.sender.take()?;
                        Some((
                            context.message_account?.to_string(),
                            normalize_contact_email(&address).ok()?,
                        ))
                    })
                    .collect::<Vec<_>>();
                let unique = keys.iter().flatten().collect::<HashSet<_>>();
                let vip = self.dispatch_vip_senders(&unique)?;
                for ((_, action, _), key) in entries.iter_mut().zip(keys) {
                    let is_vip = key.as_ref().is_some_and(|key| vip.contains(key));
                    if !matches!(action, NotificationDispatchAction::Suppress(_)) && !is_vip {
                        *action = NotificationDispatchAction::Suppress("DO_NOT_DISTURB");
                    }
                }
            }
        }

        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(entries
            .into_iter()
            .map(|(intent, action, _)| (intent, action))
            .collect())
    }

    fn dispatch_contexts(&self, intents: &[NotificationIntent]) -> AppResult<Vec<Context>> {
        let selected = intents
            .iter()
            .map(|intent| {
                let notice = &intent.notification;
                (notice.message_id, notice.account_id, notice.folder_id)
            })
            .collect::<Vec<_>>();
        let selected = serde_json::json!(selected).to_string();
        let mut statement = self
            .conn
            .prepare_cached(
                "WITH selected AS (
                SELECT key, json_extract(value, '$[0]') AS message_id,
                       json_extract(value, '$[1]') AS account_id,
                       json_extract(value, '$[2]') AS folder_id
                FROM json_each(?1)
             )
             SELECT m.account_id, m.folder_id, m.seen, m.from_address,
                    f.name, f.path, f.special_use,
                    COALESCE(folder.mode, account.mode, 'banner'),
                    COALESCE(folder.sound, account.sound, 1),
                    d.message_id IS NOT NULL
             FROM selected s
             LEFT JOIN messages m ON m.id = s.message_id
             LEFT JOIN folders f ON f.id = m.folder_id
             LEFT JOIN notification_preferences folder
               ON folder.account_id = s.account_id AND folder.folder_id = s.folder_id
             LEFT JOIN notification_preferences account
               ON account.account_id = s.account_id AND account.folder_id = ''
             LEFT JOIN mail_notification_deliveries d
               ON d.account_id = s.account_id AND d.message_id = s.message_id
             ORDER BY s.key",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([selected], dispatch_context_from_row)
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    fn dispatch_vip_senders(&self, keys: &HashSet<&SenderKey>) -> AppResult<HashSet<SenderKey>> {
        if keys.is_empty() {
            return Ok(HashSet::new());
        }
        let mut statement = self
            .conn
            .prepare_cached(
                "SELECT c.account_id, e.normalized_address
             FROM json_each(?1) s
             JOIN contact_emails e ON e.normalized_address = json_extract(s.value, '$[1]')
             JOIN contacts c ON c.id = e.contact_id
             WHERE c.account_id = json_extract(s.value, '$[0]') AND c.vip = 1 AND c.is_deleted = 0",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = statement
            .query_map([serde_json::json!(keys).to_string()], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<HashSet<_>, _>>()
            .map_err(|error| storage_error(&error))
    }
}

fn dispatch_context_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Context> {
    let optional_uuid = |column| {
        if matches!(row.get_ref(column)?, rusqlite::types::ValueRef::Null) {
            Ok(None)
        } else {
            parse_uuid_column(row, column).map(Some)
        }
    };
    Ok(Context {
        message_account: optional_uuid(0)?,
        message_folder: optional_uuid(1)?,
        seen: row.get(2)?,
        sender: row.get(3)?,
        folder_name: row.get(4)?,
        folder_path: row.get(5)?,
        special_use: row.get(6)?,
        mode: parse_notification_mode(&row.get::<_, String>(7)?)
            .map_err(|error| app_error_to_rusqlite_error(7, error))?,
        sound: row.get(8)?,
        delivered: row.get(9)?,
    })
}

fn validate_dispatch_minute(minute_of_day: u16) -> AppResult<()> {
    if minute_of_day > 24 * 60 {
        return Err(AppError::validation(
            "DND_MINUTE_OUT_OF_RANGE",
            "minute of day must be in 0..=1440",
        ));
    }
    Ok(())
}
