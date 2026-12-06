use crate::*;

impl MailboxStore {
    /// 列出某账户的过滤规则，按优先级与名称排序。
    ///
    /// # Errors
    ///
    /// 当查询或 JSON 反序列化失败时返回错误。
    pub fn list_mail_rules(&self, account_id: mailbox_core::AccountId) -> AppResult<Vec<MailRule>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, account_id, name, enabled, priority, match_kind,
                        conditions_json, actions_json, stop_after_match
                 FROM mail_rules WHERE account_id = ?1
                 ORDER BY priority, name",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = stmt
            .query_map([account_id.to_string()], mail_rule_from_row)
            .map_err(|error| storage_error(&error))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| storage_error(&error))?;
        Ok(rows)
    }

    /// 写入/更新一条过滤规则。
    ///
    /// # Errors
    ///
    /// 当 JSON 序列化或写入失败时返回错误。
    pub fn upsert_mail_rule(&self, rule: &MailRule) -> AppResult<()> {
        let conditions_json = serde_json::to_string(&rule.conditions)
            .map_err(|error| storage_serialize_error(&error))?;
        let actions_json = serde_json::to_string(&rule.actions)
            .map_err(|error| storage_serialize_error(&error))?;
        self.conn
            .execute(
                "INSERT INTO mail_rules
                    (id, account_id, name, enabled, priority, match_kind,
                     conditions_json, actions_json, stop_after_match)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    enabled = excluded.enabled,
                    priority = excluded.priority,
                    match_kind = excluded.match_kind,
                    conditions_json = excluded.conditions_json,
                    actions_json = excluded.actions_json,
                    stop_after_match = excluded.stop_after_match",
                params![
                    rule.id.to_string(),
                    rule.account_id.to_string(),
                    rule.name,
                    i64::from(rule.enabled),
                    rule.priority,
                    rule.match_kind.as_str(),
                    conditions_json,
                    actions_json,
                    i64::from(rule.stop_after_match),
                ],
            )
            .map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 删除一条过滤规则。返回是否删除了记录。
    ///
    /// # Errors
    ///
    /// 当写入失败时返回错误。
    pub fn delete_mail_rule(&self, id: uuid::Uuid) -> AppResult<bool> {
        let changed = self
            .conn
            .execute("DELETE FROM mail_rules WHERE id = ?1", [id.to_string()])
            .map_err(|error| storage_error(&error))?;
        Ok(changed > 0)
    }

    /// 某封邮件的某条规则动作是否已成功执行过（跨同步幂等）。
    ///
    /// # Errors
    ///
    /// 查询失败时返回错误。
    pub fn rule_action_already_applied(
        &self,
        message_id: mailbox_core::MessageId,
        action_kind: &str,
        argument: &str,
    ) -> AppResult<bool> {
        let exists: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM rule_applied_actions
                 WHERE message_id = ?1 AND action_kind = ?2 AND argument = ?3",
                params![message_id.to_string(), action_kind, argument],
                |row| row.get(0),
            )
            .map_err(|error| storage_error(&error))?;
        Ok(exists > 0)
    }

    /// 记录一条已执行的规则动作。重复写入保持幂等。
    ///
    /// # Errors
    ///
    /// 写入失败时返回错误。
    pub fn record_rule_action(
        &self,
        message_id: mailbox_core::MessageId,
        action_kind: &str,
        argument: &str,
    ) -> AppResult<()> {
        let applied_at = current_unix_epoch_secs().unwrap_or(0);
        self.conn
            .execute(
                "INSERT OR IGNORE INTO rule_applied_actions
                    (message_id, action_kind, argument, applied_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![message_id.to_string(), action_kind, argument, applied_at,],
            )
            .map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 列出某账户的自动转发目标及验证状态。
    ///
    /// # Errors
    ///
    /// 当查询失败时返回错误。
    pub fn list_forward_targets(
        &self,
        account_id: mailbox_core::AccountId,
    ) -> AppResult<Vec<ForwardTarget>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, account_id, address, status, keep_copy
                 FROM forward_targets WHERE account_id = ?1 ORDER BY created_at",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = stmt
            .query_map([account_id.to_string()], forward_target_from_row)
            .map_err(|error| storage_error(&error))?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| storage_error(&error))?;
        Ok(rows)
    }

    /// 写入/更新一个转发目标（按账户 + 地址唯一）。
    ///
    /// # Errors
    ///
    /// 当写入失败时返回错误。
    pub fn upsert_forward_target(&self, target: &ForwardTarget) -> AppResult<()> {
        self.conn
            .execute(
                "INSERT INTO forward_targets (id, account_id, address, status, keep_copy)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(account_id, address) DO UPDATE SET
                    status = excluded.status,
                    keep_copy = excluded.keep_copy",
                params![
                    target.id.to_string(),
                    target.account_id.to_string(),
                    target.address,
                    target.status.as_str(),
                    i64::from(target.keep_copy),
                ],
            )
            .map_err(|error| storage_error(&error))?;
        Ok(())
    }

    /// 删除一个转发目标。返回是否删除了记录。
    ///
    /// # Errors
    ///
    /// 当写入失败时返回错误。
    pub fn delete_forward_target(&self, id: uuid::Uuid) -> AppResult<bool> {
        let changed = self
            .conn
            .execute(
                "DELETE FROM forward_targets WHERE id = ?1",
                [id.to_string()],
            )
            .map_err(|error| storage_error(&error))?;
        Ok(changed > 0)
    }

    /// 判断 vacation 是否应在去重窗口内回复某收件人；不在窗口则记录本次回复时间。
    ///
    /// 返回 `true` 表示应回复（并已记录），`false` 表示去重期内已回复过。
    ///
    /// # Errors
    ///
    /// 当写入失败时返回错误。
    pub fn vacation_should_reply_and_record(
        &self,
        account_id: mailbox_core::AccountId,
        recipient: &str,
        now_epoch_secs: i64,
        dedup_window_secs: i64,
    ) -> AppResult<bool> {
        let recipient = recipient.trim().to_ascii_lowercase();
        let last: Option<i64> = self
            .conn
            .query_row(
                "SELECT last_replied_epoch_secs FROM vacation_replies
                 WHERE account_id = ?1 AND recipient = ?2",
                params![account_id.to_string(), recipient],
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| storage_error(&error))?;
        if let Some(last) = last
            && now_epoch_secs.saturating_sub(last) < dedup_window_secs
        {
            return Ok(false);
        }
        self.conn
            .execute(
                "INSERT INTO vacation_replies (account_id, recipient, last_replied_epoch_secs)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(account_id, recipient) DO UPDATE SET
                    last_replied_epoch_secs = excluded.last_replied_epoch_secs",
                params![account_id.to_string(), recipient, now_epoch_secs],
            )
            .map_err(|error| storage_error(&error))?;
        Ok(true)
    }
}
