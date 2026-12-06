use super::*;

pub(crate) fn sequence_page(total: u32, page: u32, page_size: u32) -> AppResult<Option<String>> {
    let offset = page
        .checked_mul(page_size)
        .ok_or_else(|| AppError::validation("IMAP_PAGE_OVERFLOW", "imap page offset overflow"))?;
    if offset >= total {
        return Ok(None);
    }
    let end = total - offset;
    let start = end.saturating_sub(page_size).saturating_add(1);
    Ok(Some(format!("{start}:{end}")))
}

pub(crate) fn name_attribute_as_string(attribute: &NameAttribute<'_>) -> String {
    match attribute {
        NameAttribute::NoInferiors => "\\Noinferiors".to_owned(),
        NameAttribute::NoSelect => "\\Noselect".to_owned(),
        NameAttribute::Marked => "\\Marked".to_owned(),
        NameAttribute::Unmarked => "\\Unmarked".to_owned(),
        NameAttribute::All => "\\All".to_owned(),
        NameAttribute::Archive => "\\Archive".to_owned(),
        NameAttribute::Drafts => "\\Drafts".to_owned(),
        NameAttribute::Flagged => "\\Flagged".to_owned(),
        NameAttribute::Junk => "\\Junk".to_owned(),
        NameAttribute::Sent => "\\Sent".to_owned(),
        NameAttribute::Trash => "\\Trash".to_owned(),
        NameAttribute::Extension(value) => value.to_string(),
        _ => String::new(),
    }
}

pub(crate) fn imap_envelope_from_fetch(
    mailbox: &str,
    fetch: &async_imap::types::Fetch,
) -> Option<ImapEnvelope> {
    Some(imap_envelope_from_metadata(
        imap_uid_flags_from_fetch(mailbox, fetch)?,
        fetch.envelope(),
        fetch.bodystructure(),
        fetch.internal_date().map(|date| date.timestamp()),
        fetch.size,
    ))
}

pub(crate) fn imap_envelope_from_metadata(
    flags: ImapUidFlags,
    envelope: Option<&async_imap::imap_proto::Envelope<'_>>,
    bodystructure: Option<&BodyStructure<'_>>,
    internal_date_epoch: Option<i64>,
    wire_size: Option<u64>,
) -> ImapEnvelope {
    let (from_display_name, from_address) = envelope
        .and_then(|value| value.from.as_ref())
        .and_then(|addresses| first_envelope_address(addresses.as_slice()))
        .unwrap_or((None, None));
    ImapEnvelope {
        mailbox: flags.mailbox,
        uid: flags.uid,
        seen: flags.seen,
        flagged: flags.flagged,
        subject: envelope
            .and_then(|value| value.subject.as_ref())
            .map(|subject| decode_rfc2047(&String::from_utf8_lossy(subject))),
        from_display_name,
        from_address,
        has_attachment: bodystructure.is_some_and(bodystructure_has_attachment),
        wire_size,
        // INTERNALDATE（服务器投递时间）优先，邮件头日期兜底。
        // 禁止用本地同步时刻冒充邮件时间。
        date_epoch: internal_date_epoch.or_else(|| date_from_envelope(envelope)),
        rfc_message_id: envelope
            .and_then(|value| value.message_id.as_deref())
            .and_then(normalize_envelope_msg_id),
        in_reply_to: envelope
            .and_then(|value| value.in_reply_to.as_deref())
            .and_then(normalize_envelope_msg_id),
    }
}

fn normalize_envelope_msg_id(raw: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(raw);
    let token = text
        .split_whitespace()
        .next()
        .map(|s| s.trim().trim_matches(['<', '>']))
        .filter(|s| !s.is_empty())?;
    Some(format!("<{token}>"))
}

fn date_from_envelope(envelope: Option<&async_imap::imap_proto::Envelope<'_>>) -> Option<i64> {
    envelope
        .and_then(|value| value.date.as_ref())
        .and_then(|raw| rfc2822_date_epoch(String::from_utf8_lossy(raw).trim()))
}

/// 解析 RFC 2822 `Date:` 头值为 epoch 秒；非法/空值返回 `None`。
pub(crate) fn rfc2822_date_epoch(raw: &str) -> Option<i64> {
    if raw.is_empty() {
        return None;
    }
    // 构造最小可解析 MIME，复用 mail-parser 的 Date 解析（含时区偏移）。
    let stub = format!("Date: {raw}\r\n\r\n");
    mail_parser::MessageParser::default()
        .parse(stub.as_bytes())?
        .date()
        .map(mail_parser::DateTime::to_timestamp)
}

/// 从 `BODY.PEEK[HEADER]` 字节解析 `Date:`（缺末尾空行时补一个再解析）。
pub(crate) fn header_date_epoch(header: &[u8]) -> Option<i64> {
    let epoch_of = |bytes: &[u8]| {
        mail_parser::MessageParser::default()
            .parse(bytes)
            .and_then(|message| message.date().map(mail_parser::DateTime::to_timestamp))
    };
    if let Some(epoch) = epoch_of(header) {
        return Some(epoch);
    }
    let mut padded = header.to_vec();
    padded.extend_from_slice(b"\r\n\r\n");
    epoch_of(&padded)
}

pub(crate) fn first_envelope_address(
    addresses: &[Address<'_>],
) -> Option<(Option<String>, Option<String>)> {
    let address = addresses.first()?;
    let display_name = address
        .name
        .as_ref()
        .map(|name| decode_rfc2047(&String::from_utf8_lossy(name)));
    let mailbox_part = address
        .mailbox
        .as_ref()
        .map(|value| String::from_utf8_lossy(value).into_owned());
    let host_part = address
        .host
        .as_ref()
        .map(|value| String::from_utf8_lossy(value).into_owned());
    let email = match (mailbox_part, host_part) {
        (Some(local), Some(domain)) if !local.is_empty() && !domain.is_empty() => {
            Some(format!("{local}@{domain}"))
        }
        _ => None,
    };
    Some((display_name.filter(|value| !value.is_empty()), email))
}

pub(crate) fn bodystructure_has_attachment(structure: &BodyStructure<'_>) -> bool {
    match structure {
        BodyStructure::Multipart { bodies, common, .. } => {
            if disposition_is_attachment(common.disposition.as_ref()) {
                return true;
            }
            if bodies.len() > 1 && !bodies.iter().all(is_inline_text_structure) {
                return true;
            }
            bodies.iter().any(bodystructure_has_attachment)
        }
        BodyStructure::Basic { common, .. }
        | BodyStructure::Text { common, .. }
        | BodyStructure::Message { common, .. } => {
            disposition_is_attachment(common.disposition.as_ref())
                || !is_inline_text_structure(structure)
        }
    }
}

pub(crate) fn disposition_is_attachment(disposition: Option<&ContentDisposition<'_>>) -> bool {
    disposition.is_some_and(|value| value.ty.eq_ignore_ascii_case("attachment"))
}

pub(crate) fn is_inline_text_structure(structure: &BodyStructure<'_>) -> bool {
    let (media_type, subtype) = body_media_type(structure);
    media_type.eq_ignore_ascii_case("text")
        && matches!(
            subtype.to_ascii_lowercase().as_str(),
            "plain" | "html" | "richtext" | "enriched"
        )
}

pub(crate) fn body_media_type(structure: &BodyStructure<'_>) -> (String, String) {
    let common = match structure {
        BodyStructure::Basic { common, .. }
        | BodyStructure::Text { common, .. }
        | BodyStructure::Message { common, .. }
        | BodyStructure::Multipart { common, .. } => common,
    };
    let media_type = common.ty.ty.to_string();
    let subtype = common.ty.subtype.to_string();
    (media_type, subtype)
}

pub(crate) fn imap_uid_flags_from_fetch(
    mailbox: &str,
    fetch: &async_imap::types::Fetch,
) -> Option<ImapUidFlags> {
    let uid = fetch.uid?;
    Some(ImapUidFlags {
        mailbox: mailbox.to_owned(),
        uid,
        seen: fetch.flags().any(|flag| matches!(flag, Flag::Seen)),
        flagged: fetch.flags().any(|flag| matches!(flag, Flag::Flagged)),
    })
}

pub(crate) fn validate_imap_flag(flag: &str) -> AppResult<()> {
    if flag.trim().is_empty()
        || flag
            .chars()
            .any(|character| character.is_ascii_whitespace() || matches!(character, '(' | ')'))
    {
        return Err(AppError::validation(
            "IMAP_FLAG_INVALID",
            "imap flag must be a single atom",
        ));
    }
    Ok(())
}

/// 把 imap-proto 的配额资源名转为稳定字符串。
pub(crate) fn quota_resource_name(name: &async_imap::imap_proto::QuotaResourceName<'_>) -> String {
    use async_imap::imap_proto::QuotaResourceName;
    match name {
        QuotaResourceName::Storage => "STORAGE".to_owned(),
        QuotaResourceName::Message => "MESSAGE".to_owned(),
        QuotaResourceName::Atom(value) => value.to_string(),
    }
}

pub(crate) async fn uid_fetch_parse(
    session: &mut ImapSession,
    uid_set: &str,
    items: &str,
) -> AppResult<Vec<async_imap::types::Fetch>> {
    tokio::time::timeout(IMAP_COMMAND_DEADLINE, async {
        session
            .uid_fetch(uid_set, items)
            .await?
            .try_collect::<Vec<_>>()
            .await
    })
    .await
    .map_err(|_| {
        timeout_error(
            "IMAP_UID_FETCH_TIMEOUT",
            "UID FETCH exceeded 30 seconds".to_owned(),
        )
    })?
    .map_err(imap_command_error)
}

pub(crate) fn imap_envelope_minimal_from_fetch(
    mailbox: &str,
    fetch: &async_imap::types::Fetch,
) -> Option<ImapEnvelope> {
    let uid = fetch.uid?;
    Some(ImapEnvelope {
        mailbox: mailbox.to_owned(),
        uid,
        seen: fetch.flags().any(|flag| matches!(flag, Flag::Seen)),
        flagged: fetch.flags().any(|flag| matches!(flag, Flag::Flagged)),
        subject: Some("(信封无法解析)".to_owned()),
        from_display_name: None,
        from_address: None,
        has_attachment: false,
        wire_size: fetch.size,
        date_epoch: fetch
            .internal_date()
            .map(|date| date.timestamp())
            .or_else(|| fetch.header().and_then(header_date_epoch)),
        rfc_message_id: None,
        in_reply_to: None,
    })
}
