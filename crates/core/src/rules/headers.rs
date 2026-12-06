/// 从 RFC822 原文解析头部（在首个空行处停止，折叠续行）。
#[must_use]
pub fn parse_rfc822_headers(raw: &str) -> Vec<(String, String)> {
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

/// 从已解析头部取出 `To`/`Cc` 等地址列表（支持 `Name <addr>` 与逗号分隔）。
#[must_use]
pub fn addresses_from_rfc822_header(headers: &[(String, String)], name: &str) -> Vec<String> {
    headers
        .iter()
        .filter(|(key, _)| key.eq_ignore_ascii_case(name))
        .flat_map(|(_, value)| value.split(','))
        .filter_map(parse_header_mailbox)
        .collect()
}

pub(crate) fn parse_header_mailbox(part: &str) -> Option<String> {
    let trimmed = part.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    let addr = if let Some(start) = trimmed.rfind('<') {
        trimmed.get(start + 1..)?.trim_end_matches('>').trim()
    } else {
        trimmed
    };
    if !addr.contains('@') {
        return None;
    }
    Some(crate::normalize_email(addr))
}
