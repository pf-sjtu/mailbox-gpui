use crate::*;
use uuid::Uuid;

impl MailboxStore {
    /// 为已有 Exchange 邮件补入同一远端条目的 Message-ID。
    ///
    /// # Errors
    /// 读写存储失败时返回错误。
    pub fn backfill_ews_internet_message_id(
        &self,
        message_id: Uuid,
        item_id: &str,
        rfc_id: &str,
    ) -> AppResult<()> {
        if let Some(rfc_id) = super::threads_inbox::normalize_rfc_id_token(rfc_id) {
            self.conn
                .execute(
                    "UPDATE messages SET rfc_message_id=?3
                 WHERE id=?1 AND ews_item_id=?2 AND rfc_message_id IS NULL",
                    (message_id.to_string(), item_id, rfc_id),
                )
                .map_err(|error| storage_error(&error))?;
        }
        Ok(())
    }

    /// 现有 EWS 同步从服务端 `ItemId` 派生的初始本地 UUID。
    #[must_use]
    pub fn initial_ews_message_id(account_id: Uuid, item_id: &str) -> Uuid {
        Uuid::new_v5(
            &account_id,
            format!("mailbox:ews:item:{item_id}").as_bytes(),
        )
    }

    /// 读取已确认的远端 `ItemId`。正文缓存与本地复制不改变此映射。
    ///
    /// # Errors
    /// 数据库查询失败时返回存储错误。
    pub fn ews_item_id(&self, message_id: Uuid) -> AppResult<Option<String>> {
        self.conn
            .query_row(
                "SELECT ews_item_id FROM messages WHERE id = ?1",
                [message_id.to_string()],
                |row| row.get(0),
            )
            .optional()
            .map(Option::flatten)
            .map_err(|error| storage_error(&error))
    }

    /// 发布取回的正文。远端身份或旧缓存引用变化时保留当前状态。
    ///
    /// # Errors
    /// 数据库写入失败时返回存储错误。
    pub fn publish_ews_body(
        &self,
        message_id: Uuid,
        item_id: &str,
        previous_ref: Option<&str>,
        body_ref: &str,
        has_attachments: bool,
    ) -> AppResult<bool> {
        Self::publish_ews_body_on(
            &self.conn,
            message_id,
            item_id,
            previous_ref,
            body_ref,
            has_attachments,
        )
    }

    pub(super) fn publish_ews_body_on(
        connection: &Connection,
        message_id: Uuid,
        item_id: &str,
        previous_ref: Option<&str>,
        body_ref: &str,
        has_attachments: bool,
    ) -> AppResult<bool> {
        connection
            .execute(
            "UPDATE messages SET body_ref=?4, body_partial=0, has_attachment=has_attachment OR ?5
              WHERE id=?1 AND (CASE WHEN body_partial=0 THEN body_ref END) IS ?3
                AND (ews_item_id=?2 OR (ews_item_id IS NULL AND body_ref='ews-item:' || ?2))",
            (message_id.to_string(), item_id, previous_ref, body_ref, has_attachments),
            )
            .map(|updated| updated == 1)
            .map_err(|error| storage_error(&error))
    }

    /// 根据远端事件确认本地邮件。旧缓存行可凭确定性 UUID 对应，已换 `ItemId` 的行不回退。
    ///
    /// # Errors
    /// 查询失败或持久化的本地 UUID 无效时返回错误。
    pub fn local_message_id_for_ews_item(
        &self,
        account_id: Uuid,
        item_id: &str,
    ) -> AppResult<Option<Uuid>> {
        let account = account_id.to_string();
        let mapped: Option<String> = self
            .conn
            .query_row(
                "SELECT id FROM messages WHERE account_id = ?1 AND ews_item_id = ?2",
                (&account, item_id),
                |row| row.get(0),
            )
            .optional()
            .map_err(|error| storage_error(&error))?;
        if let Some(mapped) = mapped {
            return Uuid::parse_str(&mapped).map(Some).map_err(|_| {
                AppError::validation(
                    "EWS_MESSAGE_ID_INVALID",
                    "Exchange local message ID is invalid",
                )
            });
        }
        let stable_id = Self::initial_ews_message_id(account_id, item_id);
        let matching: bool = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM messages WHERE id = ?1 AND account_id = ?2 AND ews_item_id IS NULL)",
            (stable_id.to_string(), account), |row| row.get(0),
        ).map_err(|error| storage_error(&error))?;
        Ok(matching.then_some(stable_id))
    }

    /// 保存从服务器获得的 `ItemId`。仅在正文尚未缓存时同步更新待读引用。
    ///
    /// # Errors
    /// `ItemId` 无效、账户协议错误、邮件不存在或写入失败时返回错误。
    pub fn set_ews_item_id(&self, message_id: Uuid, item_id: &str) -> AppResult<()> {
        if item_id.trim().is_empty() {
            return Err(AppError::validation(
                "EWS_ITEM_ID_MISSING",
                "Exchange ItemId is missing",
            ));
        }
        let updated = self.conn.execute(
            "UPDATE messages
             SET ews_item_id = ?2,
                 body_ref = CASE WHEN body_ref IS NULL OR body_ref = '' OR substr(body_ref, 1, 9) = 'ews-item:'
                                 THEN 'ews-item:' || ?2 ELSE body_ref END
             WHERE id = ?1 AND EXISTS (
                 SELECT 1 FROM accounts WHERE id = messages.account_id AND protocol = 'Exchange'
             )",
            (message_id.to_string(), item_id),
        ).map_err(|error| storage_error(&error))?;
        if updated == 0 {
            return Err(AppError::validation(
                "EWS_MESSAGE_NOT_FOUND",
                "Exchange message is unavailable",
            ));
        }
        Ok(())
    }

    pub(super) fn migrate_ews_item_ids(&self) -> AppResult<()> {
        self.conn
            .execute_batch(
                "CREATE UNIQUE INDEX IF NOT EXISTS idx_messages_ews_item
                ON messages(account_id, ews_item_id) WHERE ews_item_id IS NOT NULL;",
            )
            .map_err(|error| storage_error(&error))?;
        let mut candidates = self.conn.prepare(
            "SELECT m.id, m.account_id, substr(m.body_ref, 10)
             FROM accounts a JOIN messages m ON m.account_id = a.id
             WHERE a.protocol = 'Exchange' AND substr(m.body_ref, 1, 9) = 'ews-item:' AND length(m.body_ref) > 9",
        ).map_err(|error| storage_error(&error))?;
        let rows = candidates
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(|error| storage_error(&error))?;
        let mut backfill = self
            .conn
            .prepare("UPDATE messages SET ews_item_id = ?2 WHERE id = ?1 AND ews_item_id IS NULL")
            .map_err(|error| storage_error(&error))?;
        for row in rows {
            let (message, account, item_id) = row.map_err(|error| storage_error(&error))?;
            if let (Ok(message_id), Ok(account_id)) =
                (Uuid::parse_str(&message), Uuid::parse_str(&account))
                && message_id == Self::initial_ews_message_id(account_id, &item_id)
            {
                // 旧本地复制也会继承正文占位；只有确定性原始 UUID 能证明其归属。
                backfill
                    .execute((&message, &item_id))
                    .map_err(|error| storage_error(&error))?;
            }
        }
        // 旧版成功的 MoveItem / CopyItem 返回新 ID 后会写回待读引用。
        // 保留已完成操作与唯一引用均成立的旧本地 UUID。已确认的确定性映射优先。
        self.conn.execute_batch(
            "WITH confirmed_operations AS MATERIALIZED (
                 SELECT o.account_id, CASE WHEN json_valid(o.payload_json) THEN
                     CASE o.op_kind WHEN 'move' THEN json_extract(o.payload_json,'$.message_id')
                                    WHEN 'copy' THEN json_extract(o.payload_json,'$.new_message_id') END
                 END AS message_id
                 FROM outbox_operations o JOIN accounts a ON a.id = o.account_id
                 WHERE a.protocol = 'Exchange' AND o.status = 'done' AND o.op_kind IN ('move', 'copy')
             ), unique_refs AS MATERIALIZED (
                 SELECT min(m.id) AS message_id, m.account_id, m.body_ref
                 FROM messages m JOIN accounts a ON a.id = m.account_id
                 WHERE a.protocol = 'Exchange' AND substr(m.body_ref, 1, 9) = 'ews-item:' AND length(m.body_ref) > 9
                 GROUP BY m.account_id, m.body_ref HAVING COUNT(*) = 1
             ) UPDATE messages AS local
             SET ews_item_id = substr(local.body_ref, 10)
             WHERE local.ews_item_id IS NULL AND local.id IN (
                 SELECT r.message_id FROM unique_refs r JOIN confirmed_operations c
                     ON c.account_id = r.account_id AND c.message_id = r.message_id
                 WHERE NOT EXISTS (
                     SELECT 1 FROM messages known WHERE known.account_id = r.account_id
                         AND known.ews_item_id = substr(r.body_ref, 10)
                 )
             );",
        ).map_err(|error| storage_error(&error))
    }
}
