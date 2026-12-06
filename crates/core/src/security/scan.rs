use super::*;

/// 扫描 HTML 邮件中的远程资源与可疑链接。
#[must_use]
pub fn scan_mail_html_security(html: &str) -> MailSecurityScanResult {
    let mut remote_resources = scan_remote_resources(html);
    remote_resources.extend(scan_css_urls(html));

    let tracking_pixel_count = remote_resources
        .iter()
        .filter(|resource| resource.tracking_pixel)
        .count();
    let suspicious_links = scan_links(html);

    MailSecurityScanResult {
        remote_resources,
        tracking_pixel_count,
        has_phishing_risk: !suspicious_links.is_empty(),
        suspicious_links,
    }
}

pub(crate) fn scan_remote_resources(html: &str) -> Vec<RemoteResourceCandidate> {
    tags(html)
        .into_iter()
        .filter_map(|tag| {
            let name = tag_name(tag)?;
            let kind = match name.as_str() {
                "img" => RemoteResourceKind::Image,
                "iframe" => RemoteResourceKind::Iframe,
                "link" => RemoteResourceKind::Stylesheet,
                _ => return None,
            };
            let url = attr_value(tag, if name == "link" { "href" } else { "src" })?;
            if !is_remote_url(&url) {
                return None;
            }
            Some(RemoteResourceCandidate {
                kind,
                url,
                blocked: true,
                tracking_pixel: kind == RemoteResourceKind::Image && is_tracking_pixel(tag),
            })
        })
        .collect()
}

pub(crate) fn scan_css_urls(html: &str) -> Vec<RemoteResourceCandidate> {
    let mut resources = Vec::new();
    let mut rest = html;
    while let Some(index) = rest.to_ascii_lowercase().find("url(") {
        rest = &rest[index + 4..];
        let Some(end) = rest.find(')') else {
            break;
        };
        let raw = rest[..end].trim().trim_matches(['"', '\'']);
        if is_remote_url(raw) {
            resources.push(RemoteResourceCandidate {
                kind: RemoteResourceKind::CssUrl,
                url: raw.to_owned(),
                blocked: true,
                tracking_pixel: false,
            });
        }
        rest = &rest[end + 1..];
    }
    resources
}

pub(crate) fn scan_links(html: &str) -> Vec<SuspiciousLinkFinding> {
    let mut findings = Vec::new();
    let lower = html.to_ascii_lowercase();
    let mut offset = 0;
    while let Some(relative_start) = lower[offset..].find("<a") {
        let start = offset + relative_start;
        let Some(open_end_relative) = lower[start..].find('>') else {
            break;
        };
        let open_end = start + open_end_relative;
        let open_tag = &html[start..=open_end];
        let Some(href) = attr_value(open_tag, "href") else {
            offset = open_end + 1;
            continue;
        };
        let close_start = lower[open_end + 1..]
            .find("</a>")
            .map_or(open_end + 1, |value| open_end + 1 + value);
        let display_text = strip_tags(&html[open_end + 1..close_start]);
        if let Some(finding) = analyze_link(&display_text, &href) {
            findings.push(finding);
        }
        offset = close_start.saturating_add(4);
    }
    findings
}
