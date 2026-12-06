use super::*;
use async_imap::imap_proto::{AttributeValue, Response};
use qresync::{ReconcileSnapshot, run_checked};
use std::fmt::Debug;
use tokio::io::{AsyncRead, AsyncWrite};

pub(super) async fn examine_body_mailbox<T: AsyncRead + AsyncWrite + Debug + Unpin + Send>(
    session: &mut async_imap::Session<T>,
    mailbox: &str,
    expected_uid_validity: Option<u64>,
) -> AppResult<()> {
    let selected = imap_command_with_deadline("EXAMINE", session.examine(mailbox)).await?;
    if let Some(expected) = expected_uid_validity {
        super::flags::verify_selected_uid_validity(selected.uid_validity, expected)?;
    }
    Ok(())
}

fn body_uidvalidity_changed() -> AppError {
    network_error(
        "IMAP_UIDVALIDITY_CHANGED_REQUIRES_RESYNC",
        "邮件服务器的文件夹标识已变化，请先重新同步文件夹。".to_owned(),
        true,
    )
}

async fn fetch_body_on_session(
    session: &mut ImapSession,
    uid: u32,
    expected_uid_validity: Option<u64>,
) -> AppResult<Vec<u8>> {
    // 已经由本次 EXAMINE 验证，IMAP 服务器的 UIDVALIDITY 是正的 u32。
    let snapshot = expected_uid_validity
        .and_then(|expected| u32::try_from(expected).ok())
        .map(|uid_validity| ReconcileSnapshot {
            uid_validity,
            highest_modseq: None,
        });
    let mut body = None;
    let mut repeated = false;
    let accepted = run_checked(session, &format!("UID FETCH {uid} (UID BODY.PEEK[])"), snapshot, |response, _| {
        let Response::Fetch(_, attributes) = response else { return };
        let mut uids = attributes.iter().filter_map(|attribute| match attribute {
            AttributeValue::Uid(value) => Some(*value),
            _ => None,
        });
        if uids.next() != Some(uid) || uids.next().is_some() {
            return;
        }
        for attribute in attributes {
            match attribute {
                AttributeValue::BodySection { section: None, index: None, data: Some(bytes) }
                | AttributeValue::Rfc822(Some(bytes)) => {
                    if body.is_some() {
                        repeated = true;
                    } else {
                        body = Some(bytes.to_vec());
                    }
                }
                _ => {}
            }
        }
    }).await.map_err(|error| {
        if matches!(&error, AppError::Network { code, .. } if code == "IMAP_RECONCILE_UIDVALIDITY_CHANGED") {
            body_uidvalidity_changed()
        } else {
            error
        }
    })?;
    if !accepted || repeated {
        return Err(network_error(
            "IMAP_BODY_FETCH_FAILED",
            "邮件服务器未确认已返回完整正文，请稍后重试。".to_owned(),
            true,
        ));
    }
    body.ok_or_else(|| AppError::NotFound {
        code: "IMAP_BODY_NOT_FOUND".to_owned(),
        message: "邮件服务器没有返回这封邮件的正文。".to_owned(),
    })
}

impl AsyncImapClient {
    /// 按 mailbox + UID 拉取原始 RFC 822 邮件。
    ///
    /// # Errors
    ///
    /// 当连接、认证、EXAMINE 或 FETCH 失败时返回错误。
    pub async fn fetch_message_body(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        uid: u32,
        kind: ImapAuthKind,
    ) -> AppResult<Vec<u8>> {
        self.fetch_message_body_inner(username, secret, mailbox, uid, kind, None)
            .await
    }

    /// 用本地映射的 `UIDVALIDITY` 验证远端文件夹后，再按 UID 取完整正文。
    ///
    /// # Errors
    ///
    /// 当连接、认证、选箱或拉取失败，或服务器文件夹版本不匹配时返回错误。
    pub async fn fetch_message_body_checked(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        uid: u32,
        kind: ImapAuthKind,
        expected_uid_validity: u64,
    ) -> AppResult<Vec<u8>> {
        self.fetch_message_body_inner(
            username,
            secret,
            mailbox,
            uid,
            kind,
            Some(expected_uid_validity),
        )
        .await
    }

    async fn fetch_message_body_inner(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        uid: u32,
        kind: ImapAuthKind,
        expected_uid_validity: Option<u64>,
    ) -> AppResult<Vec<u8>> {
        let mut session = self.login(username, secret, kind).await?;
        examine_body_mailbox(&mut session, mailbox, expected_uid_validity).await?;
        let body = fetch_body_on_session(&mut session, uid, expected_uid_validity).await?;
        logout_quietly(session).await;
        Ok(body)
    }

    /// 选择 mailbox 并执行一次 IMAP IDLE 等待。
    ///
    /// 返回 `Notified` 表示服务端有 EXISTS/EXPUNGE/FETCH 等任意新数据，调用方应退出
    /// IDLE 后触发该文件夹增量同步；返回 `Timeout` 表示本轮等待无变化，调用方可续约。
    ///
    /// `should_stop` 每 10s 轮询一次（app lock/账户移除/退出等取消源），返回 true
    /// 时通过 `ManualInterrupt` 立即中止本轮 IDLE 并正常 `DONE`+logout。
    ///
    /// # Errors
    ///
    /// 当连接、认证、SELECT、IDLE 初始化或 DONE 失败时返回错误。
    pub async fn idle_wait_once(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        kind: ImapAuthKind,
        wait_timeout: Duration,
        should_stop: impl Fn() -> bool,
    ) -> AppResult<ImapIdleOutcome> {
        let mut session = self.login(username, secret, kind).await?;
        session.select(mailbox).await.map_err(imap_command_error)?;
        let mut handle = session.idle();
        handle.init().await.map_err(imap_command_error)?;
        let response = {
            let renew_deadline = tokio::time::Instant::now() + wait_timeout;
            let (wait, stop) = handle.wait_with_timeout(wait_timeout);
            let mut stop = Some(stop);
            tokio::pin!(wait);
            loop {
                tokio::select! {
                    result = &mut wait => break result.map_err(imap_command_error)?,
                    () = tokio::time::sleep_until(renew_deadline) => {
                        stop.take();
                    }
                    // 看门狗：10s 粒度响应取消源（锁/移除/退出），不产生任何网络 I/O。
                    () = tokio::time::sleep(Duration::from_secs(10)) => {
                        // drop StopSource 使 wait 返回 ManualInterrupt，下一轮 break。
                        if should_stop() {
                            stop.take();
                        }
                    }
                }
            }
        };
        let session = handle.done().await.map_err(imap_command_error)?;
        logout_quietly(session).await;
        Ok(match response {
            IdleResponse::NewData(_) => ImapIdleOutcome::Notified,
            IdleResponse::Timeout | IdleResponse::ManualInterrupt => ImapIdleOutcome::Timeout,
        })
    }

    /// `UID SEARCH SINCE <date>`，返回匹配 UID（升序）。
    ///
    /// `since_imap_date` 格式为 IMAP 日期，如 `10-Mar-2026`。
    ///
    /// # Errors
    ///
    /// 当连接、认证、EXAMINE 或 SEARCH 失败时返回错误。
    pub async fn uid_search_since(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        since_imap_date: &str,
        kind: ImapAuthKind,
    ) -> AppResult<Vec<u32>> {
        let mut session = self.login(username, secret, kind).await?;
        session.examine(mailbox).await.map_err(imap_command_error)?;
        let query = format!("SINCE {since_imap_date}");
        let ids = session
            .uid_search(query)
            .await
            .map_err(imap_command_error)?;
        logout_quietly(session).await;
        let mut uids = ids.into_iter().collect::<Vec<_>>();
        uids.sort_unstable();
        Ok(uids)
    }
}
