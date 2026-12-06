pub(crate) fn tags(html: &str) -> Vec<&str> {
    let mut values = Vec::new();
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        rest = &rest[start..];
        let Some(end) = rest.find('>') else {
            break;
        };
        values.push(&rest[..=end]);
        rest = &rest[end + 1..];
    }
    values
}

pub(crate) fn tag_name(tag: &str) -> Option<String> {
    let body = tag.trim_start_matches('<').trim_start_matches('/').trim();
    let name = body
        .split(|ch: char| ch.is_ascii_whitespace() || ch == '>' || ch == '/')
        .next()?
        .to_ascii_lowercase();
    if name.is_empty() { None } else { Some(name) }
}

pub(crate) fn attr_value(tag: &str, attr: &str) -> Option<String> {
    let mut rest = tag;
    let needle = attr.to_ascii_lowercase();
    loop {
        let lower = rest.to_ascii_lowercase();
        let index = lower.find(&needle)?;
        let before = rest[..index].chars().next_back();
        let after_index = index + needle.len();
        let after = rest[after_index..].chars().next();
        let boundary_before = before.is_none_or(|ch| !is_attr_name_char(ch));
        let boundary_after = after.is_none_or(|ch| !is_attr_name_char(ch));
        if boundary_before && boundary_after {
            let mut tail = rest[after_index..].trim_start();
            if !tail.starts_with('=') {
                return None;
            }
            tail = tail[1..].trim_start();
            return if let Some(value) = tail.strip_prefix('"') {
                value.find('"').map(|end| value[..end].to_owned())
            } else if let Some(value) = tail.strip_prefix('\'') {
                value.find('\'').map(|end| value[..end].to_owned())
            } else {
                let value = tail
                    .split(|ch: char| ch.is_ascii_whitespace() || ch == '>' || ch == '/')
                    .next()
                    .unwrap_or_default();
                Some(value.to_owned())
            };
        }
        rest = &rest[after_index..];
    }
}

pub(crate) fn is_attr_name_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | ':')
}

pub(crate) fn is_remote_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

pub(crate) fn strip_tags(value: &str) -> String {
    let mut output = String::new();
    let mut inside_tag = false;
    for ch in value.chars() {
        match ch {
            '<' => inside_tag = true,
            '>' => inside_tag = false,
            _ if !inside_tag => output.push(ch),
            _ => {}
        }
    }
    output
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}
