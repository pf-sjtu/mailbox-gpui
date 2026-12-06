use crate::*;

impl MailboxStore {
    /// 为新入库邮件生成系统通知候选。
    ///
    /// # Errors
    ///
    /// 当邮件或文件夹查询失败时返回错误。
    pub fn new_mail_notification_candidate(
        &self,
        message_id: mailbox_core::MessageId,
        is_new_delivery: bool,
        max_subject_chars: usize,
    ) -> AppResult<Option<NewMailNotification>> {
        if !is_new_delivery {
            return Ok(None);
        }
        let message = self.message_envelope(message_id)?;
        let folder = self.folder_by_id(message.folder_id)?;
        if folder
            .special_use
            .or_else(|| mailbox_core::infer_special_use(&folder.name, &folder.path, []))
            != Some(SpecialUse::Inbox)
        {
            return Ok(None);
        }
        Ok(Some(NewMailNotification {
            account_id: message.account_id,
            folder_id: message.folder_id,
            message_id: message.id,
            sender: notification_sender(&message.from),
            subject: notification_subject(&message.subject, max_subject_chars),
            action_json: notification_action_json(
                message.account_id,
                message.folder_id,
                message.id,
            ),
        }))
    }

    /// 该文件夹是否已经成功完成过首轮同步基线；空 Inbox 同样可被明确标记为 ready。
    pub fn folder_delivery_baseline_ready(
        &self,
        account_id: mailbox_core::AccountId,
        folder_id: mailbox_core::FolderId,
    ) -> AppResult<bool> {
        let ready: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM folder_delivery_baselines WHERE account_id = ?1 AND folder_id = ?2)",
            (account_id.to_string(), folder_id.to_string()),
            |row| row.get(0),
        ).map_err(|error| storage_error(&error))?;
        Ok(ready)
    }

    /// 在 provider 的整轮网络同步及本地提交均成功后标记基线完成；失败路径不得调用。
    pub fn mark_folder_delivery_baseline(
        &self,
        account_id: mailbox_core::AccountId,
        folder_id: mailbox_core::FolderId,
    ) -> AppResult<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO folder_delivery_baselines (account_id, folder_id, ready_at_epoch_secs)
             VALUES (?1, ?2, ?3)",
            (account_id.to_string(), folder_id.to_string(), current_unix_epoch_secs().unwrap_or(0)),
        ).map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 全部账户 `special_use=inbox` 未读合计。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn count_inbox_unread_total(&self) -> AppResult<u32> {
        let count: i64 = self
            .conn
            .query_row(
                "
                SELECT COUNT(*)
                FROM messages
                INNER JOIN folders ON folders.id = messages.folder_id
                WHERE folders.special_use = 'inbox' AND messages.seen = 0
                ",
                [],
                |row| row.get(0),
            )
            .map_err(|error| storage_error(&error))?;
        Ok(u32::try_from(count).unwrap_or(u32::MAX))
    }

    /// 为新入库邮件生成包含 VIP 与免打扰判断的通知决策。
    ///
    /// # Errors
    ///
    /// 当邮件、文件夹、联系人或免打扰配置查询失败时返回错误。
    pub fn new_mail_notification_decision(
        &self,
        message_id: mailbox_core::MessageId,
        is_new_delivery: bool,
        max_subject_chars: usize,
        minute_of_day: u16,
    ) -> AppResult<Option<NewMailNotificationDecision>> {
        let message = self.message_envelope(message_id)?;
        let Some(notification) =
            self.new_mail_notification_candidate(message_id, is_new_delivery, max_subject_chars)?
        else {
            return Ok(None);
        };
        let is_vip = self.sender_is_vip(message.account_id, &message.from.address)?;
        let priority = if is_vip {
            NotificationPriority::Vip
        } else {
            NotificationPriority::Normal
        };
        Ok(Some(NewMailNotificationDecision {
            notification,
            priority,
            strong_reminder: priority == NotificationPriority::Vip,
            suppressed_by_dnd: self.do_not_disturb_active_at(minute_of_day, is_vip)?,
        }))
    }

    pub(crate) fn sender_is_vip(
        &self,
        account_id: mailbox_core::AccountId,
        address: &str,
    ) -> AppResult<bool> {
        // IMAP 信封可能没有可用于联系人匹配的发件地址。
        let Ok(normalized) = normalize_contact_email(address) else {
            return Ok(false);
        };
        self.conn
            .prepare_cached(
                "
                SELECT EXISTS(
                SELECT 1
                FROM contact_emails
                JOIN contacts ON contacts.id = contact_emails.contact_id
                WHERE contacts.account_id = ?1
                    AND contacts.vip = 1
                    AND contacts.is_deleted = 0
                    AND contact_emails.normalized_address = ?2
                )
                ",
            )
            .map_err(|error| storage_error(&error))?
            .query_row((account_id.to_string(), normalized), |row| row.get(0))
            .map_err(|error| storage_error(&error))
    }
}
