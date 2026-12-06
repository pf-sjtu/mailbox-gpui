use super::*;

/// 经精确邮件头核验的归档远端副本。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImapArchiveCopyLookup {
    /// 没有精确匹配。
    Missing,
    /// 无法确认唯一副本。
    Ambiguous,
    /// 同一只读会话获取的唯一副本信封。
    Unique(ImapEnvelope),
}

impl AsyncImapClient {
    /// 在同一只读会话中查找精确副本并获取其信封。
    ///
    /// # Errors
    /// 认证、版本、身份或响应完整性校验失败时返回错误。
    pub async fn find_archive_copy_checked(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        kind: ImapAuthKind,
        expected_uid_validity: u64,
        message_id: &str,
    ) -> AppResult<ImapArchiveCopyLookup> {
        let normalized = normalize_imap_message_id(message_id).ok_or_else(|| {
            AppError::validation(
                "IMAP_MESSAGE_ID_INVALID",
                "无法用无效的 Message-ID 查找邮件。",
            )
        })?;
        let mut session = self
            .login_with_transport(username, secret, kind, |stream| {
                Ingress::new(stream, SEARCH_RESPONSE_LIMIT)
            })
            .await?;
        let outcome =
            find_on_session(&mut session, mailbox, expected_uid_validity, &normalized).await?;
        let _ = tokio::time::timeout(IMAP_COMMAND_DEADLINE, session.logout()).await;
        Ok(outcome)
    }
}

pub(super) async fn find_on_session<T: AsyncRead + AsyncWrite + Debug + Unpin + Send>(
    session: &mut async_imap::Session<Ingress<T>>,
    mailbox: &str,
    validity: u64,
    identity: &str,
) -> AppResult<ImapArchiveCopyLookup> {
    let uid = match super::find_on_session(session, mailbox, validity, identity).await? {
        ImapMessageIdLookup::Missing => return Ok(ImapArchiveCopyLookup::Missing),
        ImapMessageIdLookup::Ambiguous => return Ok(ImapArchiveCopyLookup::Ambiguous),
        ImapMessageIdLookup::Unique(uid) => uid,
    };
    session.get_mut().reset(256 * 1024, 64 * 1024);
    let result = super::super::fetch::checked::envelopes(
        session,
        ReconcileSnapshot {
            uid_validity: u32::try_from(validity).map_err(|_| incomplete())?,
            highest_modseq: None,
        },
        mailbox,
        &uid.to_string(),
    )
    .await;
    let mut rows = verify_command_result(session, result)?;
    if rows.len() != 1 || rows[0].uid != uid {
        return Err(incomplete());
    }
    let mut envelope = rows.remove(0);
    if envelope
        .rfc_message_id
        .as_deref()
        .is_some_and(|value| normalize_imap_message_id(value).as_deref() != Some(identity))
    {
        return Err(incomplete());
    }
    envelope.rfc_message_id = Some(identity.to_owned());
    Ok(ImapArchiveCopyLookup::Unique(envelope))
}
