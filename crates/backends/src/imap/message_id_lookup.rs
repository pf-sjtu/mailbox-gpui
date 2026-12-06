use super::*;
use async_imap::imap_proto::{
    AttributeValue, MailboxDatum, MessageSection, Response, ResponseCode, SectionPath, Status,
};
use checked_ingress::Ingress;
use qresync::{ReconcileSnapshot, run_checked};
use std::{collections::HashMap, fmt::Debug};
use tokio::io::{AsyncRead, AsyncWrite};

mod archive;
mod headers;
pub use archive::ImapArchiveCopyLookup;
use headers::{HeaderIdentity, parse_message_id_headers};
pub use headers::{normalize_imap_message_id, single_imap_message_id_header};

const CANDIDATE_LIMIT: usize = 32;
const HEADER_LIMIT: usize = 8 * 1024;
const SEARCH_RESPONSE_LIMIT: usize = 64 * 1024;
const HEADER_RESPONSE_SLACK: usize = 16 * 1024;

/// 对同一 IMAP 文件夹中 Message-ID 的精确查找结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImapMessageIdLookup {
    /// 搜索已完成，没有找到精确匹配。
    Missing,
    /// 经核验的唯一 UID。
    Unique(u32),
    /// 响应完整，但候选数或邮件头不足以确认唯一 UID。
    Ambiguous,
}

impl AsyncImapClient {
    /// 在选定版本的 IMAP 文件夹只读搜索 Message-ID，并逐一核验候选的邮件头。
    ///
    /// # Errors
    /// Message-ID 无效、认证或选箱失败，以及读取到不完整或不一致的 IMAP 响应时返回错误。
    pub async fn find_uid_by_message_id_checked(
        &self,
        username: &str,
        secret: &str,
        mailbox: &str,
        kind: ImapAuthKind,
        expected_uid_validity: u64,
        message_id: &str,
    ) -> AppResult<ImapMessageIdLookup> {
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

async fn find_on_session<T: AsyncRead + AsyncWrite + Debug + Unpin + Send>(
    session: &mut async_imap::Session<Ingress<T>>,
    mailbox: &str,
    expected_uid_validity: u64,
    message_id: &str,
) -> AppResult<ImapMessageIdLookup> {
    let snapshot = examine_for_lookup(session, mailbox, expected_uid_validity).await?;
    let candidates = search_candidates(session, snapshot, message_id).await?;
    if candidates.is_empty() {
        return Ok(ImapMessageIdLookup::Missing);
    }
    if candidates.len() > CANDIDATE_LIMIT {
        return Ok(ImapMessageIdLookup::Ambiguous);
    }
    let headers = candidate_headers(session, snapshot, &candidates).await?;
    if headers.values().any(|identity| {
        matches!(
            identity,
            HeaderIdentity::Duplicate | HeaderIdentity::Invalid
        )
    }) {
        return Ok(ImapMessageIdLookup::Ambiguous);
    }
    let mut exact = headers
        .into_iter()
        .filter_map(|(uid, identity)| match identity {
            HeaderIdentity::Single(value) if value == message_id => Some(uid),
            _ => None,
        });
    Ok(match (exact.next(), exact.next()) {
        (Some(uid), None) => ImapMessageIdLookup::Unique(uid),
        (None, _) => ImapMessageIdLookup::Missing,
        _ => ImapMessageIdLookup::Ambiguous,
    })
}

async fn examine_for_lookup<T: AsyncRead + AsyncWrite + Debug + Unpin + Send>(
    session: &mut async_imap::Session<Ingress<T>>,
    mailbox: &str,
    expected_uid_validity: u64,
) -> AppResult<ReconcileSnapshot> {
    if mailbox.contains(['\r', '\n', '\0']) {
        return Err(AppError::validation(
            "IMAP_MAILBOX_INVALID",
            "文件夹名称含有不支持的控制字符。",
        ));
    }
    let snapshot = ReconcileSnapshot {
        uid_validity: u32::try_from(expected_uid_validity).map_err(|_| incomplete())?,
        highest_modseq: None,
    };
    session.get_mut().reset(SEARCH_RESPONSE_LIMIT, HEADER_LIMIT);
    let command = format!("EXAMINE {}", quote_mailbox(mailbox));
    let mut selected = None;
    let result = run_checked(session, &command, Some(snapshot), |response, _| {
        if let Response::Data {
            status: Status::Ok,
            code: Some(ResponseCode::UidValidity(actual)),
            ..
        }
        | Response::Done {
            status: Status::Ok,
            code: Some(ResponseCode::UidValidity(actual)),
            ..
        } = response
        {
            // run_checked 已检查每个出现在选箱响应中的 UIDVALIDITY。
            selected = Some(*actual);
        }
    })
    .await;
    if !verify_command_result(session, result)? {
        return Err(incomplete());
    }
    flags::verify_selected_uid_validity(selected, expected_uid_validity)?;
    Ok(snapshot)
}

async fn search_candidates<T: AsyncRead + AsyncWrite + Debug + Unpin + Send>(
    session: &mut async_imap::Session<Ingress<T>>,
    snapshot: ReconcileSnapshot,
    message_id: &str,
) -> AppResult<Vec<u32>> {
    session.get_mut().reset(SEARCH_RESPONSE_LIMIT, HEADER_LIMIT);
    let command = format!("UID SEARCH HEADER Message-ID {}", quote_mailbox(message_id));
    let (mut searched, mut repeated) = (None, false);
    let result = run_checked(session, &command, Some(snapshot), |response, _| {
        if let Response::MailboxData(MailboxDatum::Search(uids)) = response {
            if searched.is_some() {
                repeated = true;
            } else {
                searched = Some(uids.clone());
            }
        }
    })
    .await;
    if !verify_command_result(session, result)? || repeated {
        return Err(incomplete());
    }
    let mut candidates = searched.ok_or_else(incomplete)?;
    candidates.sort_unstable();
    if candidates.first() == Some(&0) || candidates.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(incomplete());
    }
    Ok(candidates)
}

async fn candidate_headers<T: AsyncRead + AsyncWrite + Debug + Unpin + Send>(
    session: &mut async_imap::Session<Ingress<T>>,
    snapshot: ReconcileSnapshot,
    candidates: &[u32],
) -> AppResult<HashMap<u32, HeaderIdentity>> {
    session.get_mut().reset(
        candidates.len() * (HEADER_LIMIT + 1024) + HEADER_RESPONSE_SLACK,
        HEADER_LIMIT,
    );
    let command = format!(
        "UID FETCH {} (UID BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])",
        format_uid_set(candidates)
    );
    let mut headers = HashMap::with_capacity(candidates.len());
    let mut invalid = false;
    let result = run_checked(session, &command, Some(snapshot), |response, raw| {
        if let Response::Fetch(_, attributes) = response {
            invalid |= collect_single_header(attributes, raw, candidates, &mut headers).is_none();
        }
    })
    .await;
    if !verify_command_result(session, result)? || invalid || headers.len() != candidates.len() {
        return Err(incomplete());
    }
    Ok(headers)
}

fn collect_single_header(
    attributes: &[AttributeValue<'_>],
    raw: &[u8],
    candidates: &[u32],
    headers: &mut HashMap<u32, HeaderIdentity>,
) -> Option<()> {
    let (mut uid, mut literal) = (None, None);
    for attr in attributes {
        match attr {
            AttributeValue::Uid(value) if uid.replace(*value).is_some() => return None,
            AttributeValue::BodySection {
                section: Some(SectionPath::Full(MessageSection::Header)),
                index: None,
                data: Some(data),
            } if literal.is_none() => literal = Some(data.as_ref()),
            AttributeValue::BodySection { .. } => return None,
            _ => {}
        }
    }
    // FLAGS 等通知不包含选取的邮件头，不能直接当作候选结果。
    if let Some(literal) = literal {
        let uid = uid.filter(|uid| candidates.binary_search(uid).is_ok())?;
        if !has_exact_wire_selector(raw, literal) || headers.contains_key(&uid) {
            return None;
        }
        headers.insert(uid, parse_message_id_headers(literal, true));
    }
    Some(())
}

fn has_exact_wire_selector(raw: &[u8], literal: &[u8]) -> bool {
    // imap-proto 将 HEADER、HEADER.FIELDS 和 HEADER.FIELDS.NOT 都映射到 Header。
    // 检查该 literal 的线上前缀，避免把意外返回的整份邮件头视为约定的字段。
    const SELECTORS: [&[u8]; 2] = [
        b" BODY[HEADER.FIELDS (MESSAGE-ID)]",
        b" BODY[HEADER.FIELDS (\"MESSAGE-ID\")]",
    ];
    let Some(line_end) = raw.iter().position(|byte| *byte == b'\n') else {
        return false;
    };
    let Some(first_line) = raw[..line_end].strip_suffix(b"}\r") else {
        return false;
    };
    let Some(literal_start) = first_line.iter().rposition(|byte| *byte == b'{') else {
        return false;
    };
    let Some(prefix) = first_line[..literal_start].strip_suffix(b" ") else {
        return false;
    };
    let length = std::str::from_utf8(&first_line[literal_start + 1..])
        .ok()
        .and_then(|value| value.parse::<usize>().ok());
    length == Some(literal.len())
        && raw[line_end + 1..].starts_with(literal)
        && SELECTORS.iter().any(|selector| {
            prefix
                .get(prefix.len().saturating_sub(selector.len())..)
                .is_some_and(|end| end.eq_ignore_ascii_case(selector))
        })
}

fn incomplete() -> AppError {
    AppError::Network {
        code: "IMAP_MESSAGE_ID_LOOKUP_INCOMPLETE".to_owned(),
        message: "服务器未完整返回邮件标识的核验结果，请同步后重试。".to_owned(),
        retryable: true,
    }
}

fn verify_command_result<T, U>(
    session: &async_imap::Session<Ingress<T>>,
    result: AppResult<U>,
) -> AppResult<U>
where
    T: AsyncRead + AsyncWrite + Debug + Unpin + Send,
{
    if session.get_ref().exceeded {
        return Err(AppError::Network {
            code: "IMAP_MESSAGE_ID_LOOKUP_LIMIT".to_owned(),
            message: "邮件标识核验的服务器响应超出大小限制。".to_owned(),
            retryable: false,
        });
    }
    result.map_err(|error| match error {
        AppError::Network { ref code, .. } if code == "IMAP_RECONCILE_UIDVALIDITY_CHANGED" => {
            AppError::Network {
                code: "IMAP_UIDVALIDITY_CHANGED_REQUIRES_RESYNC".to_owned(),
                message: "邮件标识核验期间文件夹版本发生变化，请先同步文件夹。".to_owned(),
                retryable: true,
            }
        }
        AppError::Network { ref code, .. } if code == "IMAP_RECONCILE_STREAM" => incomplete(),
        error => error,
    })
}

#[cfg(all(test, feature = "insecure-tls-sandbox"))]
mod greenmail;
#[cfg(test)]
mod tests;
