use crate::*;

impl MailboxStore {
    /// 读取一个账户的本地标签清单。
    ///
    /// # Errors
    /// 数据库读取失败时返回错误。
    pub fn local_label_catalog(&self, account: mailbox_core::AccountId) -> AppResult<Vec<String>> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT DISTINCT l.label FROM message_labels l JOIN messages m ON m.id=l.message_id
             WHERE m.account_id=?1 ORDER BY l.label COLLATE NOCASE, l.label",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = stmt
            .query_map([account.to_string()], |row| row.get(0))
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 在已加载的邮件 ID 中查询一个本地标签，避免返回整账户的命中结果。
    ///
    /// # Errors
    /// 输入无法序列化或查询失败时返回错误。
    pub fn match_local_label(
        &self,
        account: mailbox_core::AccountId,
        label: &str,
        ids: &[mailbox_core::MessageId],
    ) -> AppResult<Vec<String>> {
        let serialized = serde_json::to_string(ids).map_err(|error| {
            AppError::validation("MESSAGE_LABEL_INVALID_IDS", error.to_string())
        })?;
        let mut stmt = self
            .conn
            .prepare(
                "SELECT l.message_id FROM json_each(?3) i
             JOIN messages m ON m.id=i.value AND m.account_id=?1
             JOIN message_labels l ON l.message_id=m.id AND l.label=?2",
            )
            .map_err(|error| storage_error(&error))?;
        let rows = stmt
            .query_map((account.to_string(), label, serialized), |row| row.get(0))
            .map_err(|error| storage_error(&error))?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|error| storage_error(&error))
    }

    /// 原子地替换一个账户的本地标签；目标已存在时合并。
    ///
    /// # Errors
    /// 标签为空、超长、使用系统保留名，或者事务失败时返回错误。
    pub fn rename_local_label(
        &self,
        account: mailbox_core::AccountId,
        from: &str,
        to: &str,
    ) -> AppResult<usize> {
        let to = to.trim();
        if [from, to].iter().any(|value| {
            value.trim().is_empty()
                || value.eq_ignore_ascii_case("junk")
                || value.chars().count() > 128
        }) {
            return Err(AppError::validation(
                "MESSAGE_LABEL_INVALID",
                "标签为空、超长或属于系统保留标签",
            ));
        }
        if from == to {
            return Ok(0);
        }
        let account = account.to_string();
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        tx.execute(
            "INSERT OR IGNORE INTO message_labels(message_id, label)
             SELECT l.message_id, ?3 FROM message_labels l JOIN messages m ON m.id=l.message_id
             WHERE m.account_id=?1 AND l.label=?2",
            (&account, from, to),
        )
        .map_err(|error| storage_error(&error))?;
        let count = tx.execute(
            "DELETE FROM message_labels WHERE label=?2 AND message_id IN (SELECT id FROM messages WHERE account_id=?1)",
            (&account, from),
        ).map_err(|error| storage_error(&error))?;
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(count)
    }
}
