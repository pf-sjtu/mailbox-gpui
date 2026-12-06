use super::*;

pub(crate) fn analyze_link(display_text: &str, href: &str) -> Option<SuspiciousLinkFinding> {
    let mut reasons = Vec::new();
    let target_host = host_from_url(href);

    if has_bad_percent_encoding(href) || (href.contains("://") && target_host.is_none()) {
        reasons.push(SuspiciousLinkReason::MalformedUrl);
    }

    if let Some(host) = target_host.as_deref() {
        if host.parse::<IpAddr>().is_ok() {
            reasons.push(SuspiciousLinkReason::IpAddressHost);
        }
        if host.contains("xn--") {
            reasons.push(SuspiciousLinkReason::PunycodeHost);
        }
        if is_known_shortener(host) {
            reasons.push(SuspiciousLinkReason::KnownShortener);
        }
        if let Some(display_host) = host_from_display_text(display_text)
            && !same_or_subdomain(&display_host, host)
        {
            reasons.push(SuspiciousLinkReason::DisplayDomainMismatch);
        }
        if href.len() > 2_048 || href.matches('%').count() > 12 {
            reasons.push(SuspiciousLinkReason::ObfuscatedUrl);
        }
    }

    if reasons.is_empty() {
        None
    } else {
        Some(SuspiciousLinkFinding {
            display_text: display_text.trim().to_owned(),
            href: href.to_owned(),
            target_host,
            reasons,
        })
    }
}

pub(crate) fn is_tracking_pixel(tag: &str) -> bool {
    let width = attr_value(tag, "width").and_then(|value| parse_dimension(&value));
    let height = attr_value(tag, "height").and_then(|value| parse_dimension(&value));
    matches!((width, height), (Some(0 | 1), Some(0 | 1)))
}

pub(crate) fn parse_dimension(value: &str) -> Option<u32> {
    let digits: String = value
        .trim()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

pub(crate) fn host_from_url(url: &str) -> Option<String> {
    let (_, after_scheme) = url.split_once("://")?;
    let authority = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .trim();
    if authority.is_empty() || authority.contains(char::is_whitespace) {
        return None;
    }
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = if host_port.starts_with('[') {
        host_port
            .find(']')
            .map(|end| host_port[1..end].to_owned())?
    } else {
        host_port
            .split(':')
            .next()
            .unwrap_or_default()
            .trim_end_matches('.')
            .to_owned()
    };
    if host.is_empty() {
        None
    } else {
        Some(host.to_ascii_lowercase())
    }
}

pub(crate) fn host_from_display_text(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains("://") {
        return host_from_url(trimmed);
    }
    let candidate = trimmed
        .trim_start_matches("www.")
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .trim_end_matches('.');
    if candidate.contains('.') && !candidate.contains(char::is_whitespace) {
        Some(candidate.to_ascii_lowercase())
    } else {
        None
    }
}

pub(crate) fn same_or_subdomain(display_host: &str, target_host: &str) -> bool {
    display_host == target_host || target_host.ends_with(&format!(".{display_host}"))
}

pub(crate) fn has_bad_percent_encoding(url: &str) -> bool {
    let bytes = url.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len()
                || !bytes[index + 1].is_ascii_hexdigit()
                || !bytes[index + 2].is_ascii_hexdigit()
            {
                return true;
            }
            index += 3;
        } else {
            index += 1;
        }
    }
    false
}

pub(crate) fn is_known_shortener(host: &str) -> bool {
    matches!(
        host.trim_start_matches("www."),
        "bit.ly"
            | "t.co"
            | "tinyurl.com"
            | "goo.gl"
            | "ow.ly"
            | "is.gd"
            | "buff.ly"
            | "rebrand.ly"
            | "cutt.ly"
            | "s.id"
    )
}
