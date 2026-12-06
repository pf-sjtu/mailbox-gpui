use super::super::*;
use async_imap::imap_proto::{AttributeValue, MailboxDatum, Response};
use qresync::{ReconcileSnapshot, run_checked};
use std::fmt::Debug;
use tokio::io::{AsyncRead, AsyncWrite};

pub(in crate::imap) async fn search_since<T: AsyncRead + AsyncWrite + Debug + Unpin + Send>(
    session: &mut async_imap::Session<T>,
    snapshot: ReconcileSnapshot,
    imap_date: &str,
) -> AppResult<Vec<u32>> {
    let mut result = Vec::new();
    let mut search_responses = 0usize;
    let command = format!("UID SEARCH SINCE {imap_date}");
    let accepted = run_checked(session, &command, Some(snapshot), |response, _| {
        if let Response::MailboxData(MailboxDatum::Search(uids)) = response {
            search_responses += 1;
            result.extend(uids);
        }
    })
    .await?;
    if accepted && search_responses == 1 && !result.contains(&0) {
        result.sort_unstable();
        result.dedup();
        Ok(result)
    } else {
        Err(envelope_command_failed("UID SEARCH"))
    }
}

pub(in crate::imap) async fn envelopes<T: AsyncRead + AsyncWrite + Debug + Unpin + Send>(
    session: &mut async_imap::Session<T>,
    snapshot: ReconcileSnapshot,
    mailbox: &str,
    uid_set: &str,
) -> AppResult<Vec<ImapEnvelope>> {
    let mut batch = Vec::new();
    let command = format!("UID FETCH {uid_set} {ENVELOPE_FETCH_ITEMS}");
    let accepted = run_checked(session, &command, Some(snapshot), |response, _| {
        if let Response::Fetch(_, attributes) = response
            && let Some(row) = envelope_from_attributes(mailbox, attributes)
        {
            batch.push(row);
        }
    })
    .await?;
    if accepted {
        Ok(batch)
    } else {
        Err(envelope_command_failed("UID FETCH"))
    }
}

fn envelope_from_attributes(
    mailbox: &str,
    attributes: &[AttributeValue<'_>],
) -> Option<ImapEnvelope> {
    let (mut uid, mut flags, mut internal_date, mut envelope, mut bodystructure) =
        (None, None, None, None, None);
    let mut wire_size = None;
    for attribute in attributes {
        match attribute {
            AttributeValue::Uid(value) => uid = Some(*value),
            AttributeValue::Flags(value) => flags = Some(value),
            AttributeValue::InternalDate(value) => internal_date = Some(value.as_ref()),
            AttributeValue::Envelope(value) => envelope = Some(value.as_ref()),
            AttributeValue::BodyStructure(value) => bodystructure = Some(value),
            AttributeValue::Rfc822Size(value) => wire_size = Some(*value),
            _ => {}
        }
    }
    let uid = uid.filter(|value| *value > 0)?;
    // 同连接仍可能收到其他客户端触发的无信封 FLAGS 更新，不作为新邮件入库。
    let envelope = envelope?;
    let flags = flags?;
    let contains = |name| flags.iter().any(|flag| flag.eq_ignore_ascii_case(name));
    let uid_flags = ImapUidFlags {
        mailbox: mailbox.to_owned(),
        uid,
        seen: contains("\\Seen"),
        flagged: contains("\\Flagged"),
    };
    // INTERNALDATE 将年月日用短横线隔开，这里转换后复用邮件日期解析。
    let internal_date = internal_date
        .and_then(|date| rfc2822_date_epoch(date.trim().replacen('-', " ", 2).as_str()));
    Some(imap_envelope_from_metadata(
        uid_flags,
        Some(envelope),
        bodystructure,
        internal_date,
        wire_size,
    ))
}

fn envelope_command_failed(command: &str) -> AppError {
    network_error(
        "IMAP_ENVELOPE_COMMAND_FAILED",
        format!("邮件服务器未确认 {command} 完成，本批同步游标保留。"),
        true,
    )
}
