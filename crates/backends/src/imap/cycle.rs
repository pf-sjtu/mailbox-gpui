use super::*;

impl AsyncImapClient {
    /// 例行同步周期：**单会话** `EXAMINE` → 信封拉取 → FLAGS 对账回拉。
    ///
    /// 把信封同步与 flags 对账（删除检测 + `CHANGEDSINCE` 回放）合进同一条
    /// `TCP/TLS/LOGIN` 连接，取代原先「同步一条会话 + 对账 examine + flags 一条会话」
    /// 的三连接形态。对账内容由 `consumer.reconcile_plan` 在信封拉取完成后给出。
    ///
    /// # Errors
    ///
    /// 当连接、认证、`EXAMINE`、信封拉取、FLAGS 拉取或消费者钩子失败时返回错误。
    pub async fn visit_folder_cycle(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        kind: ImapAuthKind,
        batch_limit: u32,
        consumer: &mut dyn ImapEnvelopeBatchConsumer,
    ) -> AppResult<FolderCycleOutcome> {
        let (mut session, qresync_enabled) = self
            .open_cycle_session(username, secret, kind, true)
            .await?;
        let result = self
            .folder_cycle_on_session_with_qresync(
                &mut session,
                mailbox,
                batch_limit,
                consumer,
                qresync_enabled,
            )
            .await;
        if result.is_ok() {
            logout_quietly(session).await;
        }
        result
    }

    /// 在**已有**已认证会话上执行单夹例行周期，供调用方跨多个 mailbox 复用连接。
    ///
    /// # Errors
    ///
    /// 当 `EXAMINE`、信封拉取、FLAGS 拉取或消费者钩子失败时返回错误；调用方应视
    /// 错误为会话可能已损坏并重连。
    pub async fn folder_cycle_on_session(
        &self,
        session: &mut ImapSession,
        mailbox: &str,
        batch_limit: u32,
        consumer: &mut dyn ImapEnvelopeBatchConsumer,
    ) -> AppResult<FolderCycleOutcome> {
        self.folder_cycle_on_session_with_qresync(session, mailbox, batch_limit, consumer, false)
            .await
    }

    /// 执行同会话周期，复用认证后协商的 QRESYNC 结果。
    ///
    /// # Errors
    ///
    /// 只读选箱、网络拉取、对账验证或本地信封提交失败时返回错误。
    pub async fn folder_cycle_on_session_with_qresync(
        &self,
        session: &mut ImapSession,
        mailbox: &str,
        batch_limit: u32,
        consumer: &mut dyn ImapEnvelopeBatchConsumer,
        qresync_enabled: bool,
    ) -> AppResult<FolderCycleOutcome> {
        let mailbox_info = imap_command_with_deadline("EXAMINE", session.examine(mailbox)).await?;
        let status = ImapMailboxStatus {
            exists: mailbox_info.exists,
            uid_validity: mailbox_info.uid_validity.map(u64::from),
            uid_next: mailbox_info.uid_next.map(u64::from),
            highest_modseq: mailbox_info.highest_modseq,
        };
        let directive = consumer.begin(&status).await?;
        let uid_validity = mailbox_info
            .uid_validity
            .filter(|value| *value > 0)
            .ok_or_else(|| {
                AppError::validation("IMAP_UIDVALIDITY_MISSING", "同步缺少有效 UIDVALIDITY")
            })?;
        let snapshot = qresync::ReconcileSnapshot {
            uid_validity,
            highest_modseq: status.highest_modseq,
        };
        execute_fetch_directive(
            session,
            mailbox,
            &status,
            batch_limit,
            directive,
            consumer,
            Some(snapshot),
        )
        .await?;
        if let Some(plan) = consumer.verified_reconcile_plan()? {
            let upper = status
                .uid_next
                .filter(|value| *value > 0)
                .and_then(|value| u32::try_from(value - 1).ok())
                .ok_or_else(|| {
                    AppError::validation("IMAP_UIDNEXT_MISSING", "对账缺少有效 UIDNEXT")
                })?;
            let delta = match (qresync_enabled, plan.since) {
                (true, Some(since)) => {
                    qresync::fetch_delta(session, mailbox, snapshot, upper, since).await?
                }
                _ => None,
            };
            let reconciliation = match delta {
                Some(delta) => delta,
                None => {
                    qresync::fetch_verified_full(session, mailbox, snapshot, upper, status.exists)
                        .await?
                }
            };
            return Ok(FolderCycleOutcome {
                status,
                all_flags: Vec::new(),
                changed_flags: None,
                verified_reconciliation: Some(reconciliation),
            });
        }
        let (all_flags, changed_flags) = match consumer.reconcile_plan().await? {
            Some(plan) if !plan.uids.is_empty() => {
                let changed_since = plan
                    .changed_since
                    .filter(|_| status.highest_modseq.is_some_and(|modseq| modseq > 0));
                reconcile_flags_single_pass_on_session(
                    session,
                    mailbox,
                    &plan.uids,
                    changed_since,
                    batch_limit,
                )
                .await?
            }
            _ => (Vec::new(), None),
        };
        Ok(FolderCycleOutcome {
            status,
            all_flags,
            changed_flags,
            verified_reconciliation: None,
        })
    }

    /// 打开可跨多个文件夹复用的会话，并在首次选箱前协商 QRESYNC。
    ///
    /// # Errors
    ///
    /// 认证失败时返回错误。协商导致流失效时，重新认证并回退为普通会话。
    pub async fn open_cycle_session(
        &self,
        username: &str,
        secret: &str,
        kind: ImapAuthKind,
        allow_qresync: bool,
    ) -> AppResult<(ImapSession, bool)> {
        let mut session = self.login(username, secret, kind).await?;
        if !allow_qresync {
            return Ok((session, false));
        }
        if let Ok(enabled) = qresync::enable_qresync(&mut session).await {
            Ok((session, enabled))
        } else {
            drop(session);
            Ok((self.login(username, secret, kind).await?, false))
        }
    }

    /// 打开一条已认证会话交给调用方复用（如同账户多文件夹共享连接）。
    ///
    /// # Errors
    ///
    /// 当连接、TLS 或认证失败时返回错误。
    pub async fn open_session(
        &self,
        username: &str,
        secret: &str,
        kind: ImapAuthKind,
    ) -> AppResult<ImapSession> {
        self.login(username, secret, kind).await
    }

    /// 关闭调用方持有的会话；失败静默。
    pub async fn close_session(session: ImapSession) {
        logout_quietly(session).await;
    }
}
