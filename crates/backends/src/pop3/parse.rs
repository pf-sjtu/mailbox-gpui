use super::*;

/// 解析 POP3 单行响应。
///
/// # Errors
///
/// `-ERR`、空行或未知响应前缀会返回错误。
pub fn parse_single_line_response(line: &str) -> AppResult<String> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    if let Some(rest) = trimmed.strip_prefix("+OK") {
        Ok(rest.trim_start().to_owned())
    } else if let Some(rest) = trimmed.strip_prefix("-ERR") {
        Err(auth_error("POP3_NEGATIVE_RESPONSE", rest.trim_start()))
    } else {
        Err(protocol_error(
            "POP3_RESPONSE_INVALID",
            format!("invalid pop3 response: {trimmed}"),
        ))
    }
}

/// 解析 POP3 多行响应体并处理 dot-stuffing。
///
/// # Errors
///
/// 缺少终止点或含孤立 CR/LF 时返回协议错误。
pub fn parse_multiline_response_lines(lines: &[String]) -> AppResult<Vec<String>> {
    let mut parsed = Vec::new();
    for line in lines {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed == "." {
            return Ok(parsed);
        }
        parsed.push(
            trimmed
                .strip_prefix("..")
                .map_or_else(|| trimmed.to_owned(), |value| format!(".{value}")),
        );
    }
    Err(protocol_error(
        "POP3_MULTILINE_UNTERMINATED",
        "pop3 multiline response was not terminated",
    ))
}

/// 解析 `UIDL` 多行响应。
///
/// # Errors
///
/// 当序号或 UIDL 缺失时返回协议错误。
pub fn parse_uidl_lines(lines: &[String]) -> AppResult<Vec<(u32, String)>> {
    lines
        .iter()
        .map(|line| {
            let mut parts = line.split_whitespace();
            let number = parts
                .next()
                .ok_or_else(|| protocol_error("POP3_UIDL_INVALID", "missing UIDL number"))?
                .parse::<u32>()
                .map_err(|error| protocol_error("POP3_UIDL_INVALID", error.to_string()))?;
            let uidl = parts
                .next()
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| protocol_error("POP3_UIDL_INVALID", "missing UIDL value"))?;
            Ok((number, uidl.to_owned()))
        })
        .collect()
}

/// 解析 `LIST` 多行响应。
///
/// # Errors
///
/// 当序号或大小无效时返回协议错误。
pub fn parse_list_lines(lines: &[String]) -> AppResult<Vec<(u32, u64)>> {
    lines
        .iter()
        .map(|line| {
            let mut parts = line.split_whitespace();
            let number = parts
                .next()
                .ok_or_else(|| protocol_error("POP3_LIST_INVALID", "missing LIST number"))?
                .parse::<u32>()
                .map_err(|error| protocol_error("POP3_LIST_INVALID", error.to_string()))?;
            let size = parts
                .next()
                .ok_or_else(|| protocol_error("POP3_LIST_INVALID", "missing LIST size"))?
                .parse::<u64>()
                .map_err(|error| protocol_error("POP3_LIST_INVALID", error.to_string()))?;
            Ok((number, size))
        })
        .collect()
}

pub(crate) fn merge_uidl_and_list(
    uidl_lines: &[String],
    list_lines: &[String],
) -> AppResult<Vec<Pop3MessageMeta>> {
    let sizes = parse_list_lines(list_lines)?;
    let uidls = parse_uidl_lines(uidl_lines)?;
    let mut metas = uidls
        .into_iter()
        .map(|(number, uidl)| Pop3MessageMeta {
            number,
            uidl,
            size: sizes
                .iter()
                .find_map(|(list_number, size)| (*list_number == number).then_some(*size)),
        })
        .collect::<Vec<_>>();
    metas.sort_by_key(|meta| meta.number);
    Ok(metas)
}

pub(crate) fn parse_stat_line(line: &str) -> AppResult<Pop3Stat> {
    let mut parts = line.split_whitespace();
    let count = parts
        .next()
        .ok_or_else(|| protocol_error("POP3_STAT_INVALID", "missing message count"))?
        .parse::<u32>()
        .map_err(|error| protocol_error("POP3_STAT_INVALID", error.to_string()))?;
    let size = parts
        .next()
        .ok_or_else(|| protocol_error("POP3_STAT_INVALID", "missing mailbox size"))?
        .parse::<u64>()
        .map_err(|error| protocol_error("POP3_STAT_INVALID", error.to_string()))?;
    Ok(Pop3Stat { count, size })
}

pub(crate) fn pop3_envelope_from_raw(
    account_id: AccountId,
    folder_id: FolderId,
    uidl: &str,
    raw: &str,
) -> MessageEnvelope {
    let headers = parse_headers(raw);
    let subject = header_value(&headers, "subject")
        .map(crate::imap::decode_rfc2047)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "(no subject)".to_owned());
    let from = header_value(&headers, "from")
        .map(str::to_owned)
        .unwrap_or_default();
    let date_epoch = header_value(&headers, "date")
        .and_then(|value| crate::imap::rfc2822_date_epoch(value.trim()));
    let rfc_message_id = header_value(&headers, "message-id").and_then(normalize_message_id_token);
    let in_reply_to = header_value(&headers, "in-reply-to")
        .and_then(normalize_message_id_token)
        .or_else(|| {
            header_value(&headers, "references").and_then(|value| {
                value
                    .split_whitespace()
                    .rev()
                    .find_map(normalize_message_id_token)
            })
        });
    MessageEnvelope {
        id: pop3_message_id(account_id, folder_id, uidl),
        account_id,
        folder_id,
        from: parse_email_address(&from),
        subject,
        snippet: message_snippet(raw),
        seen: false,
        flagged: false,
        pinned: false,
        has_attachment: raw
            .to_ascii_lowercase()
            .contains("content-disposition: attachment"),
        date_epoch,
        thread_id: None,
        rfc_message_id,
        in_reply_to,
        snoozed_until_epoch: None,
        category_bucket: None,
        sub_kind: None,
        extracted_code: None,
        is_vip: false,
    }
}

fn header_value<'a>(headers: &'a [(String, String)], target: &str) -> Option<&'a str> {
    headers
        .iter()
        .find_map(|(name, value)| name.eq_ignore_ascii_case(target).then_some(value.as_str()))
}

fn normalize_message_id_token(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if let (Some(start), Some(end)) = (trimmed.find('<'), trimmed.rfind('>'))
        && start < end
    {
        let inner = trimmed[start + 1..end].trim();
        return (!inner.is_empty()).then(|| format!("<{inner}>"));
    }
    let clean = trimmed.trim_matches(['<', '>']).trim();
    (!clean.is_empty() && clean.contains('@')).then(|| format!("<{clean}>"))
}

pub(crate) fn parse_headers(raw: &str) -> Vec<(String, String)> {
    let mut headers: Vec<(String, String)> = Vec::new();
    for line in raw.lines() {
        if line.trim().is_empty() {
            break;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            if let Some((_, value)) = headers.last_mut() {
                value.push(' ');
                value.push_str(line.trim());
            }
            continue;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_owned(), value.trim().to_owned()));
        }
    }
    headers
}

pub(crate) fn parse_email_address(raw: &str) -> EmailAddress {
    let trimmed = raw.trim();
    if let Some((display, rest)) = trimmed.rsplit_once('<') {
        let address = rest.trim_end_matches('>').trim().to_owned();
        let decoded_display = crate::imap::decode_rfc2047(display.trim().trim_matches('"'));
        EmailAddress {
            display_name: Some(decoded_display.trim().to_owned()).filter(|value| !value.is_empty()),
            address,
        }
    } else {
        EmailAddress {
            display_name: None,
            address: trimmed.to_owned(),
        }
    }
}

pub(crate) fn message_snippet(raw: &str) -> String {
    let body = raw.split_once("\r\n\r\n").map_or_else(
        || raw.split_once("\n\n").map_or("", |(_, body)| body),
        |(_, body)| body,
    );
    body.split_whitespace()
        .take(24)
        .collect::<Vec<_>>()
        .join(" ")
}
