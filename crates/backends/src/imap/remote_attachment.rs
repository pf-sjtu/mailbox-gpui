use super::*;
use async_imap::imap_proto::{AttributeValue, Response, SectionPath};
use checked_ingress::Ingress;
use qresync::{ReconcileSnapshot, run_checked};
use std::{fmt::Debug, io::Write};
use tokio::io::{AsyncRead, AsyncWrite};

mod decoder;
mod metadata;
use decoder::{AttachmentDecoder, Encoding};

const METADATA_LIMIT: usize = 1024 * 1024;
const RESPONSE_SLACK: usize = 64 * 1024;
const CHUNK_SIZE: u32 = 256 * 1024;
const ENCODED_LIMIT: u32 = 384 * 1024 * 1024;

/// 可单独下载的 IMAP MIME 叶子，由同一邮件的 `BODYSTRUCTURE` 生成。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImapRemoteAttachment {
    /// IMAP section 的正整数路径，例如 `2.1`。
    pub section: Vec<u32>,
    /// 展示文件名。
    pub filename: String,
    /// MIME 类型。
    pub mime_type: String,
    /// 服务器报告的传输编码态字节数。
    pub encoded_size: u32,
    encoding: Encoding,
}

/// IMAP 远端附件清单及完整邮件的兼容入口提示。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImapRemoteAttachmentList {
    /// 可以按 section 独立下载的普通附件。
    pub attachments: Vec<ImapRemoteAttachment>,
    /// 有未列出的附件类型需要通过原始 MIME 查看。
    pub requires_full: bool,
}

impl AsyncImapClient {
    /// 只查询单封邮件的 `BODYSTRUCTURE`，不下载附件或改变已读标志。
    ///
    /// # Errors
    /// 认证、选箱、远端版本校验、响应体或命令完成失败时返回错误。
    pub async fn list_remote_attachments_checked(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        uid: u32,
        kind: ImapAuthKind,
        expected_uid_validity: u64,
    ) -> AppResult<ImapRemoteAttachmentList> {
        validate_uid(uid)?;
        let (mut session, snapshot) = self
            .open_attachment_session(username, secret, mailbox, kind, expected_uid_validity)
            .await?;
        let list = read_metadata(&mut session, snapshot, uid).await?;
        let _ = tokio::time::timeout(IMAP_COMMAND_DEADLINE, session.logout()).await;
        Ok(list)
    }

    /// 流式读取一个附件，将经命令确认的分段解码写入调用方的暂存输出。
    ///
    /// # Errors
    /// 附件坐标、响应长度或编码不一致，或网络和输出写入失败时返回错误。
    /// 调用方在收到成功前应保留暂存文件，失败后丢弃。
    #[allow(
        clippy::too_many_arguments,
        reason = "沿用显式 IMAP 坐标和鉴权参数，并传入暂存输出"
    )]
    pub async fn download_remote_attachment_checked(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        uid: u32,
        kind: ImapAuthKind,
        expected_uid_validity: u64,
        attachment: &ImapRemoteAttachment,
        output: &mut (dyn Write + Send),
    ) -> AppResult<u64> {
        validate_uid(uid)?;
        if attachment.encoded_size > ENCODED_LIMIT {
            return Err(AppError::validation(
                "IMAP_ATTACHMENT_ENCODED_LIMIT",
                "附件传输尺寸超出安全上限。",
            ));
        }
        let (mut session, snapshot) = self
            .open_attachment_session(username, secret, mailbox, kind, expected_uid_validity)
            .await?;
        let list = read_metadata(&mut session, snapshot, uid).await?;
        if !list.attachments.contains(attachment) {
            return Err(AppError::validation(
                "IMAP_ATTACHMENT_LOCATOR_STALE",
                "附件的位置或描述已变化，请刷新附件列表。",
            ));
        }
        let count = download_sections(&mut session, snapshot, uid, attachment, output).await?;
        let _ = tokio::time::timeout(IMAP_COMMAND_DEADLINE, session.logout()).await;
        Ok(count)
    }

    async fn open_attachment_session(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        kind: ImapAuthKind,
        expected_uid_validity: u64,
    ) -> AppResult<(
        async_imap::Session<Ingress<CompatTlsStream>>,
        ReconcileSnapshot,
    )> {
        let mut session = self
            .login_with_transport(username, secret, kind, |stream| {
                Ingress::new(stream, METADATA_LIMIT)
            })
            .await?;
        session.get_mut().reset(METADATA_LIMIT, METADATA_LIMIT);
        let examined =
            misc_ops::examine_body_mailbox(&mut session, mailbox, Some(expected_uid_validity))
                .await;
        attachment_command_result(&session, examined)?;
        // EXAMINE 已成功确认一个有效、相等的 32 位 UIDVALIDITY。
        let uid_validity = u32::try_from(expected_uid_validity).map_err(|_| {
            AppError::validation("IMAP_UIDVALIDITY_MISSING", "无法确认附件所属的文件夹版本。")
        })?;
        Ok((
            session,
            ReconcileSnapshot {
                uid_validity,
                highest_modseq: None,
            },
        ))
    }
}

async fn read_metadata<T: AsyncRead + AsyncWrite + Debug + Unpin + Send>(
    session: &mut async_imap::Session<Ingress<T>>,
    snapshot: ReconcileSnapshot,
    uid: u32,
) -> AppResult<ImapRemoteAttachmentList> {
    session.get_mut().reset(METADATA_LIMIT, METADATA_LIMIT);
    let mut list = None;
    let mut repeated = false;
    let command = format!("UID FETCH {uid} (UID BODYSTRUCTURE)");
    let accepted = run_checked(session, &command, Some(snapshot), |response, _| {
        if let Response::Fetch(_, attributes) = response
            && correct_uid(attributes, uid)
        {
            for attribute in attributes {
                if let AttributeValue::BodyStructure(structure) = attribute {
                    if list.is_some() {
                        repeated = true;
                    } else {
                        list = Some(metadata::collect(structure));
                    }
                }
            }
        }
    })
    .await;
    if attachment_command_result(session, accepted)?
        && !repeated
        && let Some(list) = list
    {
        return Ok(list);
    }
    Err(AppError::validation(
        "IMAP_ATTACHMENT_STRUCTURE_UNAVAILABLE",
        "邮件服务器未返回可信的附件结构，可改为下载完整邮件。",
    ))
}

async fn download_sections<T: AsyncRead + AsyncWrite + Debug + Unpin + Send>(
    session: &mut async_imap::Session<Ingress<T>>,
    snapshot: ReconcileSnapshot,
    uid: u32,
    attachment: &ImapRemoteAttachment,
    output: &mut (dyn Write + Send),
) -> AppResult<u64> {
    let mut offset = 0u32;
    let mut decoder = AttachmentDecoder::new(attachment.encoding);
    loop {
        let remaining = attachment.encoded_size - offset;
        let expected = remaining.min(CHUNK_SIZE);
        let is_final = remaining == expected;
        let limit = expected as usize + usize::from(is_final);
        session.get_mut().reset(limit + RESPONSE_SLACK, limit);
        let chunk = fetch_chunk(
            session,
            snapshot,
            uid,
            &attachment.section,
            offset,
            expected,
            is_final,
        )
        .await;
        let chunk = attachment_command_result(session, chunk)?;
        decoder.push(&chunk, output)?;
        if is_final {
            return decoder.finish();
        }
        offset += expected;
    }
}

async fn fetch_chunk<T: AsyncRead + AsyncWrite + Debug + Unpin + Send>(
    session: &mut async_imap::Session<T>,
    snapshot: ReconcileSnapshot,
    uid: u32,
    section: &[u32],
    offset: u32,
    expected: u32,
    is_final: bool,
) -> AppResult<Vec<u8>> {
    let section_number = section
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(".");
    let requested = expected + u32::from(is_final);
    let command =
        format!("UID FETCH {uid} (UID BODY.PEEK[{section_number}]<{offset}.{requested}>)");
    let section_path = Some(SectionPath::Part(section.to_vec(), None));
    let mut received = None;
    let mut invalid = false;
    let accepted = run_checked(session, &command, Some(snapshot), |response, _| {
        let Response::Fetch(_, attributes) = response else {
            return;
        };
        for attribute in attributes {
            if let AttributeValue::BodySection {
                section,
                index,
                data,
            } = attribute
            {
                if correct_uid(attributes, uid)
                    && *section == section_path
                    && *index == Some(offset)
                    && let Some(bytes) = data
                        .as_deref()
                        .filter(|bytes| bytes.len() == expected as usize)
                    && received.is_none()
                {
                    received = Some(bytes.to_vec());
                } else {
                    invalid = true;
                }
            }
        }
    })
    .await?;
    if accepted
        && !invalid
        && let Some(chunk) = received
    {
        return Ok(chunk);
    }
    Err(network_error(
        "IMAP_ATTACHMENT_SECTION_INVALID",
        "邮件服务器未确认附件分段的范围或长度。".to_owned(),
        true,
    ))
}

fn correct_uid(attributes: &[AttributeValue<'_>], expected: u32) -> bool {
    let mut uids = attributes.iter().filter_map(|attribute| match attribute {
        AttributeValue::Uid(uid) => Some(*uid),
        _ => None,
    });
    uids.next() == Some(expected) && uids.next().is_none()
}

fn validate_uid(uid: u32) -> AppResult<()> {
    if uid == 0 {
        return Err(AppError::validation(
            "IMAP_ATTACHMENT_UID_INVALID",
            "附件所属邮件的 UID 不可用。",
        ));
    }
    Ok(())
}

fn attachment_command_result<T: AsyncRead + AsyncWrite + Debug + Unpin, R>(
    session: &async_imap::Session<Ingress<T>>,
    result: AppResult<R>,
) -> AppResult<R> {
    result.map_err(|error| {
        if session.get_ref().exceeded {
            AppError::validation("IMAP_ATTACHMENT_INGRESS_LIMIT", "邮件服务器返回的附件分段超过安全上限。")
        } else if matches!(&error, AppError::Network { code, .. } if code == "IMAP_RECONCILE_UIDVALIDITY_CHANGED") {
            network_error("IMAP_UIDVALIDITY_CHANGED_REQUIRES_RESYNC", "附件所属的文件夹版本已变化，请先重新同步文件夹。".to_owned(), true)
        } else {
            error
        }
    })
}

#[cfg(test)]
mod tests;
