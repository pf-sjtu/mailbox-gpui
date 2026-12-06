pub(crate) fn domain_of(address: &str) -> String {
    address.rsplit_once('@').map_or_else(
        || address.to_ascii_lowercase(),
        |(_, d)| d.to_ascii_lowercase(),
    )
}

pub(crate) const KEYWORDS: &[&str] = &[
    "unsubscribe",
    "list-unsubscribe",
    "opt-out",
    "opt out",
    "optout",
    "退订",
    "取消订阅",
    "取消訂閱",
];

pub(crate) fn text_has_keyword(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    KEYWORDS.iter().any(|k| {
        if k.is_ascii() {
            lower.contains(k)
        } else {
            text.contains(k)
        }
    })
}

/// 规范化排除词：trim、去空、去重（大小写敏感保留原文，匹配时忽略 ASCII 大小写）。
pub(crate) fn normalize_exclude_keywords(raw: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for k in raw {
        let t = k.trim();
        if t.is_empty() {
            continue;
        }
        let key = t.to_ascii_lowercase();
        if seen.insert(key) {
            out.push(t.to_owned());
        }
    }
    out
}

/// 主题/发件人/域名/正文是否命中任一排除词。
pub(crate) fn text_matches_exclude(text: &str, excludes: &[String]) -> bool {
    if excludes.is_empty() {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    excludes.iter().any(|ex| {
        let e = ex.trim();
        if e.is_empty() {
            return false;
        }
        if e.is_ascii() {
            lower.contains(&e.to_ascii_lowercase())
        } else {
            text.contains(e)
        }
    })
}

/// 按字节上限截断，但绝不切在 UTF-8 多字节字符中间（避免 panic）。
pub(crate) fn truncate_str(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

pub(crate) fn looks_like_unsub_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    lower.contains("unsubscribe")
        || lower.contains("optout")
        || lower.contains("opt-out")
        || lower.contains("list-unsubscribe")
        || lower.contains("/unsub?")
        || lower.ends_with("/unsub")
        || lower.contains("退订")
        || (lower.starts_with("mailto:") && (lower.contains("unsub") || lower.contains("remove")))
}

/// 解析实际目标，拒绝伪装成站点用户名的 URL 和控制字符。
pub(crate) fn unsubscribe_target_domain(raw: &str) -> Option<String> {
    if raw.chars().any(char::is_control) {
        return None;
    }
    let url = url::Url::parse(raw.trim()).ok()?;
    match url.scheme() {
        "http" | "https" if url.username().is_empty() && url.password().is_none() => {
            url.host_str().map(str::to_owned)
        }
        "mailto" => {
            let (user, domain) = url.path().split_once('@')?;
            (!user.is_empty()
                && !domain.is_empty()
                && domain
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-')))
            .then(|| domain.to_ascii_lowercase())
        }
        _ => None,
    }
}

pub(crate) fn header_unsubscribe_url(raw: &[u8]) -> Option<String> {
    let message = mail_parser::MessageParser::default().parse_headers(raw)?;
    let mut links = message
        .list_unsubscribe()
        .as_address()?
        .iter()
        .filter_map(mail_parser::Addr::address)
        .filter(|url| unsubscribe_target_domain(url).is_some());
    let first = links.next()?;
    // RFC 邮件头可能列出浏览器和邮件客户端两种方式，优先保留头部给出的首项。
    Some(first.to_owned())
}

/// 从文本中提取 http(s)/mailto 链接（无 regex 依赖）。
pub(crate) fn extract_urls(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let lower = text.to_ascii_lowercase();
    for scheme in ["https://", "http://", "mailto:"] {
        let mut start = 0usize;
        while let Some(rel) = lower[start..].find(scheme) {
            let abs = start + rel;
            let rest = &text[abs..];
            let end = rest
                .find(|c: char| {
                    c.is_whitespace()
                        || c == '"'
                        || c == '\''
                        || c == '<'
                        || c == '>'
                        || c == ')'
                        || c == ']'
                })
                .unwrap_or(rest.len());
            let url = rest[..end]
                .trim_end_matches(['.', ',', ';', '!', '?'])
                .split("&quot;")
                .next()
                .unwrap_or_default()
                .replace("&amp;", "&");
            if !url.is_empty() && !out.iter().any(|u| u == &url) {
                out.push(url);
            }
            start = abs + scheme.len();
            if start >= text.len() {
                break;
            }
        }
    }
    out
}

pub(crate) fn extract_unsub_urls(text: &str) -> Vec<String> {
    extract_urls(text)
        .into_iter()
        .filter(|url| looks_like_unsub_url(url) && unsubscribe_target_domain(url).is_some())
        .collect()
}
