//! 信封列表分类、OTP、延后与 VIP 元数据批量补全。

use crate::*;

impl MailboxStore {
    /// 批量填充信封的分类桶、子类型、验证码、延后时间戳与 VIP 标记（每批 ≤500）。
    ///
    /// # Errors
    ///
    /// 当数据库查询失败时返回 `AppError::Storage`。
    pub fn enrich_message_envelopes(&self, envelopes: &mut [MessageEnvelope]) -> AppResult<()> {
        if envelopes.is_empty() {
            return Ok(());
        }
        let mut index_by_id = HashMap::with_capacity(envelopes.len());
        for (idx, env) in envelopes.iter().enumerate() {
            index_by_id.insert(env.id, idx);
        }
        let ids: Vec<mailbox_core::MessageId> = envelopes.iter().map(|e| e.id).collect();
        for chunk in ids.chunks(500) {
            let placeholders = chunk
                .iter()
                .enumerate()
                .map(|(i, _)| format!("?{}", i + 1))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!(
                "
                SELECT m.id, m.thread_id, m.rfc_message_id, m.in_reply_to, m.snoozed_until_epoch,
                    COALESCE(m.category_override, m.category_bucket, s.category_bucket),
                    COALESCE(m.sub_kind, s.sub_kind),
                    COALESCE(m.extracted_code, s.extracted_code),
                    CASE WHEN EXISTS (
                        SELECT 1 FROM contacts c
                        JOIN contact_emails ce ON ce.contact_id = c.id
                        WHERE c.account_id = m.account_id
                          AND c.is_deleted = 0 AND c.vip = 1
                          AND ce.normalized_address = LOWER(TRIM(m.from_address))
                    ) THEN 1 ELSE 0 END AS is_vip
                FROM messages m
                LEFT JOIN message_ai_summaries s ON s.message_id = m.id
                WHERE m.id IN ({placeholders})
                "
            );
            let mut stmt = self
                .conn
                .prepare(&sql)
                .map_err(|error| storage_error(&error))?;
            let params: Vec<String> = chunk.iter().map(ToString::to_string).collect();
            let rows = stmt
                .query_map(params_from_iter(params.iter()), |row| {
                    Ok((
                        parse_uuid_column(row, 0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, Option<String>>(3)?,
                        row.get::<_, Option<i64>>(4)?,
                        row.get::<_, Option<String>>(5)?,
                        row.get::<_, Option<String>>(6)?,
                        row.get::<_, Option<String>>(7)?,
                        row.get::<_, i64>(8)? != 0,
                    ))
                })
                .map_err(|error| storage_error(&error))?;
            for row in rows {
                let (id, tid, rfc, reply, snooze, bucket, sub, code, vip) =
                    row.map_err(|error| storage_error(&error))?;
                if let Some(&idx) = index_by_id.get(&id) {
                    let env = &mut envelopes[idx];
                    env.thread_id = tid.and_then(|s| mailbox_core::ThreadId::parse_str(&s).ok());
                    env.rfc_message_id = rfc;
                    env.in_reply_to = reply;
                    env.snoozed_until_epoch = snooze;
                    env.category_bucket = bucket;
                    env.sub_kind = sub;
                    env.extracted_code = code;
                    env.is_vip = vip;
                }
            }
        }
        Ok(())
    }
}
