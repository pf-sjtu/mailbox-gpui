use super::*;

use uuid::Uuid;

fn filter(kind: SenderFilterKind, scope: SenderFilterScope, pattern: &str) -> SenderFilter {
    SenderFilter {
        id: Uuid::new_v4(),
        account_id: None,
        kind,
        scope,
        pattern: pattern.to_owned(),
    }
}

#[test]
fn normalizes_email_strips_plus_tag_and_case() {
    assert_eq!(
        normalize_email("User+Promo@Example.COM"),
        "user@example.com"
    );
    assert_eq!(normalize_email("  a@b.com "), "a@b.com");
}

#[test]
fn block_takes_precedence_over_allow() {
    let filters = vec![
        filter(
            SenderFilterKind::Allow,
            SenderFilterScope::Domain,
            "example.com",
        ),
        filter(
            SenderFilterKind::Block,
            SenderFilterScope::Address,
            "spam@example.com",
        ),
    ];
    assert_eq!(
        evaluate_sender(&filters, "spam@example.com"),
        SenderListDecision::Blocked
    );
    assert_eq!(
        evaluate_sender(&filters, "ok@example.com"),
        SenderListDecision::Allowed
    );
    assert_eq!(
        evaluate_sender(&filters, "x@other.com"),
        SenderListDecision::NoMatch
    );
}

#[test]
fn domain_filter_matches_subdomains() {
    let filters = vec![filter(
        SenderFilterKind::Block,
        SenderFilterScope::Domain,
        "ads.example.com",
    )];
    assert_eq!(
        evaluate_sender(&filters, "x@ads.example.com"),
        SenderListDecision::Blocked
    );
    assert_eq!(
        evaluate_sender(&filters, "x@mail.ads.example.com"),
        SenderListDecision::Blocked
    );
    assert_eq!(
        evaluate_sender(&filters, "x@example.com"),
        SenderListDecision::NoMatch
    );
}

#[test]
fn parses_spam_headers() {
    let headers = vec![
        ("X-Spam-Flag".to_owned(), "YES".to_owned()),
        ("X-Spam-Score".to_owned(), "7.3".to_owned()),
        (
            "Authentication-Results".to_owned(),
            "mx.test; spf=pass smtp.mailfrom=a.com; dkim=fail; dmarc=pass".to_owned(),
        ),
    ];
    let signals = parse_spam_signals(&headers);
    assert!(signals.flagged);
    assert_eq!(signals.score, Some(7.3));
    assert_eq!(signals.spf.as_deref(), Some("pass"));
    assert_eq!(signals.dkim.as_deref(), Some("fail"));
    assert_eq!(signals.dmarc.as_deref(), Some("pass"));
}

#[test]
fn parses_spamassassin_status_score() {
    let headers = vec![(
        "X-Spam-Status".to_owned(),
        "Yes, score=5.1 required=5.0 tests=BAYES_99".to_owned(),
    )];
    let signals = parse_spam_signals(&headers);
    assert!(signals.flagged);
    assert_eq!(signals.score, Some(5.1));
}

#[test]
fn bayes_requires_both_directions() {
    let mut model = BayesTokenCounts::default();
    model.train(&tokenize_for_bayes("free money now"), BayesLabel::Spam);
    assert_eq!(model.spam_probability(&tokenize_for_bayes("free")), None);
}

#[test]
fn bayes_classifies_after_bidirectional_training() {
    let mut model = BayesTokenCounts::default();
    for _ in 0..5 {
        model.train(
            &tokenize_for_bayes("free money winner prize claim now"),
            BayesLabel::Spam,
        );
        model.train(
            &tokenize_for_bayes("meeting agenda project schedule review"),
            BayesLabel::Ham,
        );
    }
    let spammy = model
        .spam_probability(&tokenize_for_bayes("claim your free prize money"))
        .expect("trained");
    let hammy = model
        .spam_probability(&tokenize_for_bayes("project meeting schedule"))
        .expect("trained");
    assert!(spammy > 0.6, "spammy={spammy}");
    assert!(hammy < 0.4, "hammy={hammy}");
}
