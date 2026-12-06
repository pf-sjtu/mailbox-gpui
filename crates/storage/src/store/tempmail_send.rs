use crate::*;

/// 临时邮箱发送意图的持久占用结果。
#[derive(Debug, PartialEq, Eq)]
pub enum TempMailSendClaim {
    /// 本调用拥有一次外发资格。
    Send,
    /// 此意图已确认成功，重放回执而不再次外发。
    Accepted(Option<bool>),
    /// 其他调用正在发送，或历史结果必须人工核验。
    Blocked,
    /// 历史同内容结果未明；仅显式人工核对后可恢复。
    VerificationRequired,
    /// 只读检查未发现本意图。
    NotFound,
    /// 只读检查发现明确拒绝或已人工确认未发送。
    Rejected,
}

impl MailboxStore {
    /// 原子占用临时邮箱发送意图；不依赖已 pin 的正式账户。
    ///
    /// # Errors
    /// 数据库写入失败或相同意图携带不同内容时返回错误。
    pub fn claim_temp_mail_send(
        &self,
        scope: &str,
        intent: &str,
        fingerprint: &str,
    ) -> AppResult<TempMailSendClaim> {
        self.claim_temp_mail_send_with_confirmation(scope, intent, fingerprint, false)
    }

    /// 查询同内容未决状态；不取得发送资格、不写状态、不发起网络调用。
    ///
    /// # Errors
    /// 查询失败或同意图携带不同内容时返回错误。
    pub fn temp_mail_send_state(
        &self,
        scope: &str,
        intent: &str,
        fingerprint: &str,
    ) -> AppResult<TempMailSendClaim> {
        let previous: Option<(String,String,Option<bool>)> = self.conn.query_row(
            "SELECT fingerprint,status,saved FROM temp_mail_send_attempts WHERE scope=?1 AND intent=?2",
            (scope,intent), |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)),
        ).optional().map_err(|e|storage_error(&e))?;
        if let Some((old_fingerprint, status, saved)) = &previous {
            if old_fingerprint != fingerprint {
                return Err(AppError::validation(
                    "TEMPMAIL_INTENT_CHANGED",
                    "同一发送意图的内容已变化，请明确新建发送意图",
                ));
            }
            if status == "accepted" {
                return Ok(TempMailSendClaim::Accepted(*saved));
            }
        }
        let (active, unresolved): (bool,bool) = self.conn.query_row(
            "SELECT
             EXISTS(SELECT 1 FROM temp_mail_send_attempts WHERE scope=?1 AND fingerprint=?2
                AND status='sending' AND updated_at > datetime('now','-30 minutes')),
             EXISTS(SELECT 1 FROM temp_mail_send_attempts WHERE scope=?1 AND fingerprint=?2
                AND (status='needs_verification' OR (status='sending' AND updated_at <= datetime('now','-30 minutes'))))",
            (scope,fingerprint), |r| Ok((r.get(0)?,r.get(1)?)),
        ).map_err(|e|storage_error(&e))?;
        Ok(if active {
            TempMailSendClaim::Blocked
        } else if unresolved {
            TempMailSendClaim::VerificationRequired
        } else if previous.is_some() {
            TempMailSendClaim::Rejected
        } else {
            TempMailSendClaim::NotFound
        })
    }

    /// 在同一 writer 事务内隔离跨 token 的同内容请求，并可显式恢复历史待核验记录。
    /// 活动 sending 不允许人工覆盖；30 分钟租约过期才转待核验。
    ///
    /// # Errors
    /// 查询/写入失败、意图冲突或恢复资格已变化时返回错误。
    pub fn claim_temp_mail_send_with_confirmation(
        &self,
        scope: &str,
        intent: &str,
        fingerprint: &str,
        confirm_previous_not_sent: bool,
    ) -> AppResult<TempMailSendClaim> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| storage_error(&e))?;
        // UPDATE 先取得 writer 锁，跨连接的新 UUID 也不能先读后写穿过守卫。
        tx.execute("UPDATE temp_mail_send_attempts SET status='needs_verification',updated_at=CURRENT_TIMESTAMP
            WHERE scope=?1 AND fingerprint=?2 AND status='sending' AND updated_at <= datetime('now','-30 minutes')",
            (scope,fingerprint)).map_err(|e|storage_error(&e))?;
        let state = self.temp_mail_send_state(scope, intent, fingerprint)?;
        match state {
            TempMailSendClaim::Accepted(_) | TempMailSendClaim::Blocked => {
                tx.commit().map_err(|e| storage_error(&e))?;
                return Ok(state);
            }
            TempMailSendClaim::VerificationRequired if !confirm_previous_not_sent => {
                tx.commit().map_err(|e| storage_error(&e))?;
                return Ok(state);
            }
            TempMailSendClaim::VerificationRequired => {
                tx.execute("UPDATE temp_mail_send_attempts SET status='confirmed_not_sent',updated_at=CURRENT_TIMESTAMP
                    WHERE scope=?1 AND fingerprint=?2 AND status='needs_verification'",(scope,fingerprint))
                    .map_err(|e|storage_error(&e))?;
            }
            _ if confirm_previous_not_sent => {
                return Err(AppError::validation(
                    "TEMPMAIL_VERIFICATION_NOT_REQUIRED",
                    "历史待核验记录已变化，未发送；请刷新状态后操作",
                ));
            }
            _ => {}
        }
        let changed = tx.execute(
            "INSERT INTO temp_mail_send_attempts(scope,intent,fingerprint,status) VALUES(?1,?2,?3,'sending')
             ON CONFLICT(scope,intent) DO UPDATE SET status='sending',saved=NULL,updated_at=CURRENT_TIMESTAMP
             WHERE temp_mail_send_attempts.status IN ('rejected','confirmed_not_sent') AND temp_mail_send_attempts.fingerprint=excluded.fingerprint",
            (scope,intent,fingerprint),
        ).map_err(|e| storage_error(&e))?;
        tx.commit().map_err(|e| storage_error(&e))?;
        Ok(if changed > 0 {
            TempMailSendClaim::Send
        } else {
            TempMailSendClaim::Blocked
        })
    }

    /// 持久记录 HTTP 发送结果；中断遗留的 sending 不会自动重发。
    ///
    /// # Errors
    /// 状态无效、记录缺失或写入失败时返回错误。
    pub fn finish_temp_mail_send(
        &self,
        scope: &str,
        intent: &str,
        status: &str,
        saved: Option<bool>,
    ) -> AppResult<()> {
        if !["accepted", "rejected", "needs_verification"].contains(&status) {
            return Err(AppError::validation(
                "TEMPMAIL_ATTEMPT_STATUS_INVALID",
                "发送结果状态无效",
            ));
        }
        let changed = self
            .conn
            .execute(
                "UPDATE temp_mail_send_attempts SET status=?3,saved=?4,updated_at=CURRENT_TIMESTAMP
             WHERE scope=?1 AND intent=?2 AND status='sending'",
                (scope, intent, status, saved),
            )
            .map_err(|e| storage_error(&e))?;
        if changed == 0 {
            return Err(AppError::validation(
                "TEMPMAIL_ATTEMPT_MISSING",
                "发送尝试已变化或不存在",
            ));
        }
        Ok(())
    }
}
