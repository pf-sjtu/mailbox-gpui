use super::outbox_admin::exec_cached;
use crate::*;

/// 本地同步队列操作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboxControl {
    /// 重新排队已确认失败的写入。
    Retry,
    /// 安排一次只读核对。
    Verify,
    /// 移出本地队列。
    Discard,
}

impl MailboxStore {
    /// 读取该账户邮件已有的本地收件人索引字段。
    ///
    /// # Errors
    /// 当本地索引损坏或存储读取失败时返回错误。
    pub fn outbox_indexed_recipients(
        &self,
        account_id: mailbox_core::AccountId,
        message_id: uuid::Uuid,
    ) -> AppResult<Option<String>> {
        let message = self.message_envelope(message_id)?;
        if message.account_id != account_id {
            return Ok(None);
        }
        super::search_fts::read(&self.conn, &message_id.to_string()).map(|row| {
            row.map(|row| {
                let [_, _, _, recipients, _] = row.columns;
                recipients
            })
        })
    }

    /// 在写回本地邮件身份前保存 Exchange 已返回的新 ID。
    ///
    /// # Errors
    /// 条目已离开运行态或存储失败时返回错误。
    pub fn record_outbox_ews_move_identity(
        &self,
        id: uuid::Uuid,
        account_id: mailbox_core::AccountId,
        item_id: &str,
    ) -> AppResult<()> {
        let changed = exec_cached(&self.conn,
            "UPDATE outbox_operations SET payload_json=json_set(payload_json,'$.confirmed_ews_item_id',?3)
             WHERE id=?1 AND account_id=?2 AND op_kind='move' AND status='running'",
            (id.to_string(), account_id.to_string(), item_id))?;
        if changed == 0 {
            return Err(AppError::validation(
                "OUTBOX_CONTROL_CONFLICT",
                "Outbox entry has changed",
            ));
        }
        Ok(())
    }

    /// 按账户和当前状态处理一条本地队列操作。
    ///
    /// # Errors
    /// 条目状态变化或存储失败时返回错误。
    pub fn control_outbox_operation(
        &self,
        account_id: mailbox_core::AccountId,
        id: uuid::Uuid,
        control: OutboxControl,
    ) -> AppResult<()> {
        let sql = match control {
            OutboxControl::Retry => "UPDATE outbox_operations SET status='pending',
                cycle_retry_count=0, next_attempt_at_epoch_secs=0, updated_at=CURRENT_TIMESTAMP
                WHERE id=?1 AND account_id=?2 AND status='failed' AND requires_remote_verification=0
                AND COALESCE(CASE WHEN json_valid(last_error_json)
                    THEN json_extract(last_error_json,'$.code') END,'') <> 'OUTBOX_MANUALLY_ABANDONED'
                AND (op_kind <> 'move' OR EXISTS (
                    SELECT 1 FROM messages m WHERE m.id=json_extract(payload_json,'$.message_id')
                    AND m.account_id=?2 AND m.folder_id=json_extract(payload_json,'$.target_folder_id')
                ))",
            OutboxControl::Verify => "UPDATE outbox_operations SET status='pending',
                requires_remote_verification=1, next_verification_at_epoch_secs=-1
                WHERE id=?1 AND account_id=?2 AND
                    ((status='pending' AND requires_remote_verification=1) OR status='failed_reconciliation')",
            OutboxControl::Discard => "UPDATE outbox_operations SET status='done',
                requires_remote_verification=0, next_verification_at_epoch_secs=0, updated_at=CURRENT_TIMESTAMP,
                last_error_json='{\"code\":\"OUTBOX_MANUALLY_ABANDONED\"}'
                WHERE id=?1 AND account_id=?2 AND status IN ('pending','failed','failed_reconciliation')",
        };
        if exec_cached(&self.conn, sql, (id.to_string(), account_id.to_string()))? == 0 {
            return Err(AppError::validation(
                "OUTBOX_CONTROL_CONFLICT",
                "Outbox entry has changed",
            ));
        }
        Ok(())
    }

    pub(super) fn apply_verified_ews_move(
        &self,
        id_str: &str,
        message_id: uuid::Uuid,
        previous_item_id: Option<String>,
        item_id: String,
    ) -> AppResult<usize> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|error| storage_error(&error))?;
        let changed = exec_cached(&tx,
                    "UPDATE outbox_operations SET status='done', requires_remote_verification=0,
                     next_verification_at_epoch_secs=0, last_error_json=NULL, updated_at=CURRENT_TIMESTAMP
                     WHERE id=?1 AND requires_remote_verification=1 AND op_kind='move'",
                    [id_str])?;
        if changed != 0 {
            exec_cached(&tx,
                        "UPDATE messages AS m SET ews_item_id=?2,
                         body_ref=CASE WHEN body_ref IS NULL OR body_ref='' OR substr(body_ref,1,9)='ews-item:'
                                       THEN 'ews-item:' || ?2 ELSE body_ref END
                         WHERE m.id=?1 AND (m.ews_item_id IS ?3 OR m.ews_item_id=?2)
                           AND m.account_id=(SELECT account_id FROM outbox_operations WHERE id=?4)
                           AND NOT EXISTS (SELECT 1 FROM messages other WHERE other.account_id=m.account_id
                                           AND other.ews_item_id=?2 AND other.id<>m.id)",
                        (message_id.to_string(), item_id, previous_item_id, id_str))?;
        }
        tx.commit().map_err(|error| storage_error(&error))?;
        Ok(changed)
    }
}
