use super::{
    calendar_days, callback_code, heat_level, host_port, matches_terms, protocol_id, valid_email,
};

#[test]
fn settings_lookup_combines_languages_and_ignores_case() {
    assert!(matches_terms(
        "通知 SYSTEM",
        &["系统通知", "System notifications"]
    ));
    assert!(!matches_terms(
        "通知 SMTP",
        &["系统通知", "System notifications"]
    ));
    assert!(matches_terms("  ", &[]));
}

#[test]
fn wizard_validates_email_endpoint_and_oauth_callback() {
    assert!(valid_email("me@example.org"));
    assert!(!valid_email("me @example.org"));
    assert_eq!(host_port("imap.example.org", "993"), Ok(Some(993)));
    assert!(host_port("", "993").is_err());
    assert!(host_port("imap.example.org", "0").is_err());
    let redirect = "http://127.0.0.1:5678/callback";
    assert_eq!(
        callback_code("abc", redirect, "token").as_deref(),
        Ok("abc")
    );
    assert_eq!(
        callback_code(
            "http://127.0.0.1:5678/callback?code=a%2Bb&state=token",
            redirect,
            "token"
        )
        .as_deref(),
        Ok("a+b")
    );
    assert!(
        callback_code(
            "http://127.0.0.1:5678/callback?code=abc&state=wrong",
            redirect,
            "token"
        )
        .is_err()
    );
    assert!(
        callback_code(
            "https://other.example/?code=abc&state=token",
            redirect,
            "token"
        )
        .is_err()
    );
}

#[test]
fn heatmap_preserves_zero_and_caps_color_scale() {
    assert_eq!(heat_level(0, 0), 0);
    assert_eq!(heat_level(1, u32::MAX), 1);
    assert_eq!(heat_level(5, 10), 3);
    assert_eq!(heat_level(u32::MAX, 3), 5);
}

#[test]
fn unsubscribe_filter_matches_targets_and_sender_without_matching_other_links() {
    let fields = ["Weekly News", "sender@example.org", "links.example.net"];
    assert!(matches_terms("NEWS example.net", &fields));
    assert!(!matches_terms("NEWS other.example.net", &fields));
}

#[test]
fn calendar_fills_dates_without_mail_and_ignores_outside_range() {
    let date = |day| chrono::NaiveDate::from_ymd_opt(2026, 12, day).unwrap();
    let days = calendar_days(date(5), [(date(3), 7), (date(6), 20)]);
    assert_eq!(days.len(), 30);
    assert_eq!(days[27], (date(3), 7));
    assert_eq!(days[28], (date(4), 0));
    assert_eq!(days[29], (date(5), 0));
}

#[test]
fn wizard_maps_backend_protocol_names() {
    assert_eq!(protocol_id("ImapSmtp"), "imap");
    assert_eq!(protocol_id("Pop3Smtp"), "pop3");
    assert_eq!(protocol_id("Exchange"), "ews");
}
