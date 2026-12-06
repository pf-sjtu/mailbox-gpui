use super::*;
use async_imap::imap_proto::{
    AttributeValue, ContentEncoding, ContentType, MessageSection, Response, SectionPath,
};
use mail_parser::{MessageParser, MimeHeaders};
use qresync::{ReconcileSnapshot, run_checked};
use std::{fmt::Debug, io::Write as _};
use tokio::io::{AsyncRead, AsyncWrite};

/// 无附件时允许直接全量 `BODY[]` 的体积上限（1 MiB）。
const FULL_BODY_MAX_BYTES: u32 = 1024 * 1024;
/// 单个 text 叶子超过该体积（2 MiB，传输编码态）时跳过该叶子。
const TEXT_PART_MAX_BYTES: u32 = 2 * 1024 * 1024;

/// 待拉取的 section，以及本批已收到的原始内容。
struct TextSection {
    path: Option<SectionPath>,
    item: String,
    partial_size: Option<u32>,
    bytes: Option<Vec<u8>>,
}

impl TextSection {
    fn new(path: Option<SectionPath>, item: impl Into<String>, partial_size: Option<u32>) -> Self {
        Self {
            path,
            item: item.into(),
            partial_size,
            bytes: None,
        }
    }

    fn header() -> Self {
        Self::new(
            Some(SectionPath::Full(MessageSection::Header)),
            "BODY.PEEK[HEADER]",
            None,
        )
    }

    fn leaf_sections(path: Vec<u32>) -> [Self; 2] {
        let section = path
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(".");
        [
            Self::new(
                Some(SectionPath::Part(path.clone(), Some(MessageSection::Mime))),
                format!("BODY.PEEK[{section}.MIME]"),
                None,
            ),
            Self::new(
                Some(SectionPath::Part(path, None)),
                format!("BODY.PEEK[{section}]"),
                None,
            ),
        ]
    }
}

enum BodyPlan {
    Full,
    Truncated,
    Sections(Vec<TextLeaf>),
}

struct TextLeaf {
    path: Vec<u32>,
    subtype: &'static str,
    fallback_mime: Option<Vec<u8>>,
}

impl TextLeaf {
    fn mime(self, original: Option<Vec<u8>>) -> Option<Vec<u8>> {
        original
            .filter(|headers| {
                MessageParser::default()
                    .parse_headers(headers)
                    .is_some_and(|message| {
                        message.content_type().is_some_and(|content_type| {
                            content_type.ctype().eq_ignore_ascii_case("text")
                                && content_type
                                    .subtype()
                                    .is_some_and(|value| value.eq_ignore_ascii_case(self.subtype))
                        })
                    })
            })
            .or(self.fallback_mime)
    }
}

fn fallback_text_mime(
    subtype: &str,
    content_type: &ContentType<'_>,
    encoding: &ContentEncoding<'_>,
) -> Option<Vec<u8>> {
    let encoding = match encoding {
        ContentEncoding::SevenBit => "7bit",
        ContentEncoding::EightBit => "8bit",
        ContentEncoding::Binary => "binary",
        ContentEncoding::Base64 => "base64",
        ContentEncoding::QuotedPrintable => "quoted-printable",
        ContentEncoding::Other(_) => return None,
    };
    let charset = content_type.params.as_ref().and_then(|params| {
        params
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("charset"))
            .map(|(_, value)| value.as_ref())
    });
    let mut header = format!("Content-Type: text/{subtype}").into_bytes();
    if let Some(charset) = charset {
        if charset.is_empty()
            || charset.len() > 80
            || !charset.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b':' | b'+')
            })
        {
            return None;
        }
        let _ = write!(header, "; charset=\"{charset}\"");
    }
    let _ = write!(header, "\r\nContent-Transfer-Encoding: {encoding}\r\n");
    Some(header)
}

impl AsyncImapClient {
    /// 一次 login + EXAMINE 批量拉取「仅文本正文」。
    ///
    /// 逐 UID：`BODYSTRUCTURE + RFC822.SIZE` → 无附件且 ≤1 MiB 走 `BODY.PEEK[]`
    /// 全量（`partial=false`）；否则只拉 HEADER + 各 text 叶子的
    /// `MIME`/`正文`，合成 `multipart/alternative`（`partial=true`）。
    /// 单 UID 失败只记入 `error`，不中断整批。
    ///
    /// # Errors
    ///
    /// 当连接、认证或 EXAMINE 失败时返回错误（整批失败）。
    pub async fn fetch_message_text_bodies(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        uids: &[u32],
        kind: ImapAuthKind,
    ) -> AppResult<Vec<ImapTextBodyFetch>> {
        self.fetch_text_bodies_inner(username, secret, mailbox, uids, kind, None)
            .await
    }

    /// 批量拉取轻正文，先确认本地 UID 仍属于服务器当前的邮箱版本。
    ///
    /// # Errors
    ///
    /// 当登录、选箱失败或 UIDVALIDITY 无法确认、发生变更时返回错误。
    pub async fn fetch_message_text_bodies_checked(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        uids: &[u32],
        kind: ImapAuthKind,
        expected_uid_validity: u64,
    ) -> AppResult<Vec<ImapTextBodyFetch>> {
        self.fetch_text_bodies_inner(
            username,
            secret,
            mailbox,
            uids,
            kind,
            Some(expected_uid_validity),
        )
        .await
    }

    async fn fetch_text_bodies_inner(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        uids: &[u32],
        kind: ImapAuthKind,
        expected_uid_validity: Option<u64>,
    ) -> AppResult<Vec<ImapTextBodyFetch>> {
        let mut session = self.login(username, secret, kind).await?;
        super::misc_ops::examine_body_mailbox(&mut session, mailbox, expected_uid_validity).await?;
        let snapshot = expected_uid_validity
            .and_then(|value| u32::try_from(value).ok())
            .map(|uid_validity| ReconcileSnapshot {
                uid_validity,
                highest_modseq: None,
            });
        let mut results = Vec::with_capacity(uids.len());
        // 断连时只记录当前 UID，并最多重连一次。未运行的 UID 不消耗重试预算。
        let mut relogged = false;
        for &uid in uids {
            match (TextFetchSession {
                session: &mut session,
                snapshot,
            })
            .fetch_one(uid)
            .await
            {
                Ok(result) => results.push(result),
                Err(error)
                    if has_error_code(&error, "IMAP_UIDVALIDITY_CHANGED_REQUIRES_RESYNC") =>
                {
                    return Err(error);
                }
                Err(error) => {
                    results.push(text_body_error(uid, error.to_string()));
                    if !has_error_code(&error, "IMAP_TEXT_FETCH_CONNECTION_LOST") {
                        continue;
                    }
                    if relogged {
                        return Ok(results);
                    }
                    relogged = true;
                    let Ok(mut fresh) = self.login(username, secret, kind).await else {
                        return Ok(results);
                    };
                    if let Err(error) = super::misc_ops::examine_body_mailbox(
                        &mut fresh,
                        mailbox,
                        expected_uid_validity,
                    )
                    .await
                    {
                        return if expected_uid_validity.is_some() {
                            Err(error)
                        } else {
                            Ok(results)
                        };
                    }
                    session = fresh;
                }
            }
        }
        logout_quietly(session).await;
        Ok(results)
    }
}

struct TextFetchSession<'a, T: AsyncRead + AsyncWrite + Debug + Unpin> {
    session: &'a mut async_imap::Session<T>,
    snapshot: Option<ReconcileSnapshot>,
}

impl<T: AsyncRead + AsyncWrite + Debug + Unpin + Send> TextFetchSession<'_, T> {
    async fn command(
        &mut self,
        uid: u32,
        items: &str,
        mut accept: impl FnMut(&[AttributeValue<'_>]) + Send,
    ) -> AppResult<bool> {
        let command = format!("UID FETCH {uid} {items}");
        run_checked(self.session, &command, self.snapshot, |response, _| {
            if let Response::Fetch(_, attributes) = response {
                let mut returned = attributes.iter().filter_map(|attribute| match attribute {
                    AttributeValue::Uid(value) => Some(*value),
                    _ => None,
                });
                if returned.next() == Some(uid) && returned.next().is_none() {
                    accept(attributes);
                }
            }
        })
        .await
        .map_err(|error| {
            if has_error_code(&error, "IMAP_RECONCILE_UIDVALIDITY_CHANGED") {
                network_error(
                    "IMAP_UIDVALIDITY_CHANGED_REQUIRES_RESYNC",
                    "邮件服务器的文件夹标识已变化，请先重新同步文件夹。".to_owned(),
                    true,
                )
            } else if has_error_code(&error, "IMAP_RECONCILE_STREAM") {
                network_error(
                    "IMAP_TEXT_FETCH_CONNECTION_LOST",
                    "IMAP 轻正文 FETCH 响应未完整读取，需重新连接。".to_owned(),
                    true,
                )
            } else {
                error
            }
        })
    }

    async fn fetch_one(&mut self, uid: u32) -> AppResult<ImapTextBodyFetch> {
        let mut body_paths = None;
        let mut has_attachment = None;
        let mut size = None;
        let accepted = self
            .command(uid, "(UID BODYSTRUCTURE RFC822.SIZE)", |attributes| {
                for attribute in attributes {
                    match attribute {
                        AttributeValue::BodyStructure(structure) => {
                            has_attachment = Some(bodystructure_has_attachment(structure));
                            if matches!(structure, BodyStructure::Multipart { .. }) {
                                let mut paths = Vec::new();
                                collect_text_leaves(structure, &mut Vec::new(), &mut paths);
                                body_paths = Some(paths);
                            }
                        }
                        AttributeValue::Rfc822Size(value) => size = Some(*value),
                        _ => {}
                    }
                }
            })
            .await?;
        if !accepted || (size.is_none() && has_attachment.is_none()) {
            return Err(AppError::NotFound {
                code: "IMAP_BODY_NOT_FOUND".to_owned(),
                message: format!("message not found or no metadata returned for uid {uid}"),
            });
        }
        let has_attachment = has_attachment.unwrap_or_default();
        let plan = body_plan(body_paths, has_attachment, size.unwrap_or(u64::MAX));
        let (raw, partial) = match plan {
            BodyPlan::Full => (self.full_body(uid).await, false),
            BodyPlan::Truncated => (self.truncated_single(uid).await, true),
            BodyPlan::Sections(paths) => match self.multipart_body(uid, paths).await {
                // 只有已知能放入响应缓冲的正文才允许兼容性全量读取。
                Err(error)
                    if !has_attachment
                        && size.is_some_and(|bytes| bytes < IMAP_FULL_BODY_BUFFER_LIMIT)
                        && !cannot_continue(&error) =>
                {
                    (self.full_body(uid).await, false)
                }
                result => (result, true),
            },
        };
        let (raw, error) = match raw {
            Ok(raw) => (Some(raw), None),
            Err(error) if cannot_continue(&error) => return Err(error),
            Err(error) => (None, Some(error.to_string())),
        };
        Ok(ImapTextBodyFetch {
            uid,
            wire_size: size,
            raw,
            partial,
            has_attachment,
            error,
        })
    }

    async fn full_body(&mut self, uid: u32) -> AppResult<Vec<u8>> {
        let mut section = [TextSection::new(None, "BODY.PEEK[]", None)];
        self.sections(uid, &mut section).await?;
        section[0]
            .bytes
            .take()
            .ok_or_else(|| missing_sections("BODY[] returned no data"))
    }

    async fn truncated_single(&mut self, uid: u32) -> AppResult<Vec<u8>> {
        let mut sections = [
            TextSection::header(),
            TextSection::new(
                Some(SectionPath::Part(vec![1], None)),
                format!("BODY.PEEK[1]<0.{TEXT_PART_MAX_BYTES}>"),
                Some(TEXT_PART_MAX_BYTES),
            ),
        ];
        self.sections(uid, &mut sections).await?;
        // 有些服务器只响应多项请求中的一项；不重复拉已经取得的 section。
        if sections.iter().any(|section| section.bytes.is_none()) {
            for section in &mut sections {
                self.sections(uid, std::slice::from_mut(section)).await?;
            }
        }
        let [header, body] = sections.map(|section| section.bytes);
        let (Some(header), Some(body)) = (header, body) else {
            return Err(missing_sections(
                "header/partial body fetch returned no data",
            ));
        };
        let mut raw = before_header_separator(&header).to_vec();
        raw.extend_from_slice(b"\r\n\r\n");
        raw.extend_from_slice(&body);
        Ok(raw)
    }

    async fn multipart_body(&mut self, uid: u32, text_leaves: Vec<TextLeaf>) -> AppResult<Vec<u8>> {
        if text_leaves.is_empty() {
            return Err(missing_sections("message has no fetchable text part"));
        }
        let mut sections = vec![TextSection::header()];
        sections.extend(
            text_leaves
                .iter()
                .flat_map(|leaf| TextSection::leaf_sections(leaf.path.clone())),
        );
        self.sections(uid, &mut sections).await?;
        let (header, leaves) = sections.split_at_mut(1);
        self.sections(uid, header).await?;
        let header = header[0]
            .bytes
            .take()
            .ok_or_else(|| missing_sections("header fetch returned no data"))?;
        let mut parts = Vec::new();
        for (leaf, expected) in leaves.chunks_exact_mut(2).zip(text_leaves) {
            let both_missing = leaf.iter().all(|section| section.bytes.is_none());
            self.sections(uid, leaf).await?;
            if both_missing {
                // 仅剩缺失项时逐项发送，覆盖拒绝多项查询的服务器。
                for section in leaf.iter_mut() {
                    self.sections(uid, std::slice::from_mut(section)).await?;
                }
            }
            if let Some(body) = leaf[1].bytes.take()
                && let Some(mime) = expected.mime(leaf[0].bytes.take())
            {
                parts.push((mime, body));
            }
        }
        if parts.is_empty() {
            return Err(missing_sections("server returned no usable text sections"));
        }
        Ok(synthesize_text_rfc822(&header, &parts))
    }

    async fn sections(&mut self, uid: u32, sections: &mut [TextSection]) -> AppResult<()> {
        let pending = sections
            .iter_mut()
            .filter(|section| section.bytes.is_none())
            .collect::<Vec<_>>();
        let items = match pending.as_slice() {
            [] => return Ok(()),
            [section] => section.item.clone(),
            _ => format!(
                "({})",
                pending
                    .iter()
                    .map(|section| section.item.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            ),
        };
        let mut received = vec![None; pending.len()];
        let accepted = self
            .command(uid, &items, |attributes| {
                for attribute in attributes {
                    match attribute {
                        AttributeValue::BodySection {
                            section,
                            index,
                            data: Some(bytes),
                        } => {
                            for (capture, expected) in received.iter_mut().zip(&pending) {
                                if capture.is_none()
                                    && &expected.path == section
                                    && *index == expected.partial_size.map(|_| 0)
                                    && expected
                                        .partial_size
                                        .is_none_or(|limit| bytes.len() <= limit as usize)
                                {
                                    *capture = Some(bytes.to_vec());
                                }
                            }
                        }
                        // 部分旧服务器用 RFC822/RFC822.HEADER 回复相同内容。
                        AttributeValue::Rfc822(Some(bytes))
                        | AttributeValue::Rfc822Header(Some(bytes)) => {
                            let header = matches!(attribute, AttributeValue::Rfc822Header(_));
                            for (capture, expected) in received.iter_mut().zip(&pending) {
                                if capture.is_none()
                                    && expected.partial_size.is_none()
                                    && ((!header && expected.path.is_none())
                                        || (header
                                            && expected.path
                                                == Some(SectionPath::Full(MessageSection::Header))))
                                {
                                    *capture = Some(bytes.to_vec());
                                }
                            }
                        }
                        _ => {}
                    }
                }
            })
            .await?;
        if accepted {
            for (section, bytes) in pending.into_iter().zip(received) {
                section.bytes = bytes;
            }
        }
        Ok(())
    }
}

fn body_plan(paths: Option<Vec<TextLeaf>>, has_attachment: bool, size: u64) -> BodyPlan {
    if (!has_attachment && size <= u64::from(FULL_BODY_MAX_BYTES))
        || (paths.is_none() && size <= u64::from(TEXT_PART_MAX_BYTES))
    {
        BodyPlan::Full
    } else if let Some(paths) = paths {
        BodyPlan::Sections(paths)
    } else {
        BodyPlan::Truncated
    }
}

fn has_error_code(error: &AppError, expected: &str) -> bool {
    matches!(error, AppError::Network { code, .. } if code == expected)
}

fn cannot_continue(error: &AppError) -> bool {
    has_error_code(error, "IMAP_TEXT_FETCH_CONNECTION_LOST")
        || has_error_code(error, "IMAP_UIDVALIDITY_CHANGED_REQUIRES_RESYNC")
}

fn missing_sections(message: &str) -> AppError {
    AppError::validation("IMAP_TEXT_PARTS_EMPTY", message)
}

fn text_body_error(uid: u32, error: String) -> ImapTextBodyFetch {
    ImapTextBodyFetch {
        uid,
        wire_size: None,
        raw: None,
        partial: false,
        has_attachment: false,
        error: Some(error),
    }
}

/// 遍历 `BodyStructure` 收集 text/plain、text/html 叶子（跳过 attachment 处置；
/// `message/rfc822` 不深入）。非 multipart 的单部件顶层记为 section `1`。
fn collect_text_leaves(
    structure: &BodyStructure<'_>,
    prefix: &mut Vec<u32>,
    out: &mut Vec<TextLeaf>,
) {
    match structure {
        BodyStructure::Multipart { bodies, .. } => {
            for (index, body) in bodies.iter().enumerate() {
                prefix.push(u32::try_from(index + 1).unwrap_or(u32::MAX));
                collect_text_leaves(body, prefix, out);
                prefix.pop();
            }
        }
        BodyStructure::Basic { common, other, .. } | BodyStructure::Text { common, other, .. } => {
            if !common.ty.ty.eq_ignore_ascii_case("text")
                || disposition_is_attachment(common.disposition.as_ref())
                || other.octets > TEXT_PART_MAX_BYTES
            {
                return;
            }
            let subtype = if common.ty.subtype.eq_ignore_ascii_case("plain") {
                "plain"
            } else if common.ty.subtype.eq_ignore_ascii_case("html") {
                "html"
            } else {
                return;
            };
            let path = if prefix.is_empty() {
                vec![1]
            } else {
                prefix.clone()
            };
            out.push(TextLeaf {
                path,
                subtype,
                fallback_mime: fallback_text_mime(subtype, &common.ty, &other.transfer_encoding),
            });
        }
        // message/rfc822 不深入：嵌入邮件整体跳过。
        BodyStructure::Message { .. } => {}
    }
}

/// 从原 HEADER 剔除 `Content-Type` / `Content-Transfer-Encoding`（含折行续行），
/// 换成 `multipart/alternative` 头后拼接各 text 叶子（MIME 头原文 + 传输编码态原文）。
fn synthesize_text_rfc822(header: &[u8], parts: &[(Vec<u8>, Vec<u8>)]) -> Vec<u8> {
    let boundary = format!("=mailbox-triage-{}", Uuid::new_v4().simple());
    let mut raw = Vec::new();
    let mut dropping = false;
    for line in header.split_inclusive(|byte| *byte == b'\n') {
        if matches!(line, b"\r\n" | b"\n") {
            break;
        }
        if !matches!(line.first(), Some(b' ' | b'\t')) {
            let name = line
                .split(|byte| *byte == b':')
                .next()
                .unwrap_or_default()
                .trim_ascii();
            dropping = name.eq_ignore_ascii_case(b"content-type")
                || name.eq_ignore_ascii_case(b"content-transfer-encoding");
        }
        if !dropping {
            raw.extend_from_slice(line);
        }
    }
    if !raw.is_empty() && !raw.ends_with(b"\n") {
        raw.extend_from_slice(b"\r\n");
    }
    let _ = write!(
        raw,
        "Content-Type: multipart/alternative; boundary=\"{boundary}\"\r\n\r\n"
    );
    for (mime, content) in parts {
        let _ = write!(raw, "--{boundary}\r\n");
        raw.extend_from_slice(before_header_separator(mime));
        raw.extend_from_slice(b"\r\n\r\n");
        raw.extend_from_slice(content);
        raw.extend_from_slice(b"\r\n");
    }
    let _ = write!(raw, "--{boundary}--\r\n");
    raw
}

fn before_header_separator(header: &[u8]) -> &[u8] {
    let end = header
        .iter()
        .rposition(|byte| !matches!(byte, b'\r' | b'\n'))
        .map_or(0, |index| index + 1);
    &header[..end]
}

#[cfg(test)]
mod tests;
