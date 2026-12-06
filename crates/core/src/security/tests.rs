use super::*;

#[test]
fn scan_blocks_remote_resources_and_marks_tracking_pixels() {
    let html = r#"
        <html>
          <head>
            <link rel="stylesheet" href="https://cdn.example.test/mail.css">
          </head>
          <body>
            <img src="cid:inline-logo">
            <img src="https://tracker.example.test/open.gif" width="1" height="1">
            <iframe src="https://evil.example.test/embed"></iframe>
            <div style="background-image: url('https://cdn.example.test/bg.png')"></div>
          </body>
        </html>
    "#;

    let result = scan_mail_html_security(html);

    assert_eq!(result.remote_resources.len(), 4);
    assert_eq!(result.tracking_pixel_count, 1);
    assert!(result.remote_resources.iter().all(|item| item.blocked));
    assert!(
        result
            .remote_resources
            .iter()
            .any(|item| item.kind == RemoteResourceKind::Image && item.tracking_pixel)
    );
    assert!(
        result
            .remote_resources
            .iter()
            .all(|item| !item.url.starts_with("cid:"))
    );
}

#[test]
fn scan_flags_mismatched_ip_punycode_shortener_and_malformed_links() {
    let html = r#"
        <a href="https://secure.example.test/login">https://bank.example.test/login</a>
        <a href="http://192.168.1.1/reset">router</a>
        <a href="https://xn--pple-43d.example/signin">Apple</a>
        <a href="https://bit.ly/abc">promo</a>
        <a href="https://example.test/%zz">broken</a>
    "#;

    let result = scan_mail_html_security(html);

    assert_eq!(result.suspicious_links.len(), 5);
    assert!(result.has_phishing_risk);
    assert!(result.suspicious_links.iter().any(|link| {
        link.reasons
            .contains(&SuspiciousLinkReason::DisplayDomainMismatch)
    }));
    assert!(
        result
            .suspicious_links
            .iter()
            .any(|link| link.reasons.contains(&SuspiciousLinkReason::IpAddressHost))
    );
    assert!(
        result
            .suspicious_links
            .iter()
            .any(|link| link.reasons.contains(&SuspiciousLinkReason::PunycodeHost))
    );
    assert!(
        result
            .suspicious_links
            .iter()
            .any(|link| link.reasons.contains(&SuspiciousLinkReason::KnownShortener))
    );
    assert!(
        result
            .suspicious_links
            .iter()
            .any(|link| link.reasons.contains(&SuspiciousLinkReason::MalformedUrl))
    );
}
