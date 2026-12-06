use super::*;

use uuid::Uuid;

fn ctx() -> MessageMatchContext {
    MessageMatchContext {
        from: "boss@work.com".to_owned(),
        to: vec!["me@example.com".to_owned()],
        cc: vec![],
        subject: "Q2 发票 review".to_owned(),
        headers: vec![("List-Id".to_owned(), String::new())],
        has_attachment: true,
    }
}

fn rule(
    match_kind: RuleMatchKind,
    conditions: Vec<RuleCondition>,
    actions: Vec<RuleAction>,
) -> MailRule {
    MailRule {
        id: Uuid::new_v4(),
        account_id: Uuid::new_v4(),
        name: "r".to_owned(),
        enabled: true,
        priority: 0,
        match_kind,
        conditions,
        actions,
        stop_after_match: false,
    }
}

fn cond(field: ConditionField, op: ConditionOp, value: &str) -> RuleCondition {
    RuleCondition {
        field,
        op,
        value: value.to_owned(),
    }
}

fn action(kind: RuleActionKind, argument: &str) -> RuleAction {
    RuleAction {
        kind,
        argument: argument.to_owned(),
    }
}

#[test]
fn all_vs_any_combinator() {
    let c = ctx();
    let all_rule = rule(
        RuleMatchKind::All,
        vec![
            cond(ConditionField::From, ConditionOp::Contains, "work.com"),
            cond(ConditionField::Subject, ConditionOp::Contains, "发票"),
        ],
        vec![action(RuleActionKind::AddLabel, "finance")],
    );
    assert!(rule_matches(&all_rule, &c));
    let all_fail = rule(
        RuleMatchKind::All,
        vec![
            cond(ConditionField::From, ConditionOp::Contains, "work.com"),
            cond(ConditionField::Subject, ConditionOp::Contains, "missing"),
        ],
        vec![],
    );
    assert!(!rule_matches(&all_fail, &c));
    let any_rule = rule(
        RuleMatchKind::Any,
        vec![
            cond(ConditionField::From, ConditionOp::Contains, "nope"),
            cond(ConditionField::Subject, ConditionOp::Contains, "review"),
        ],
        vec![],
    );
    assert!(rule_matches(&any_rule, &c));
}

#[test]
fn apply_rules_orders_and_stops() {
    let c = ctx();
    let mut high = rule(
        RuleMatchKind::Any,
        vec![cond(ConditionField::Subject, ConditionOp::Contains, "发票")],
        vec![action(RuleActionKind::AddLabel, "first")],
    );
    high.priority = 0;
    high.stop_after_match = true;
    let mut low = rule(
        RuleMatchKind::Any,
        vec![cond(ConditionField::Subject, ConditionOp::Contains, "发票")],
        vec![action(RuleActionKind::AddLabel, "second")],
    );
    low.priority = 10;
    let actions = apply_rules(&[low.clone(), high.clone()], &c);
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].argument, "first");
}

#[test]
fn missing_header_does_not_match_negative_condition_or_bypass_stop() {
    let c = ctx();
    let mut first = rule(
        RuleMatchKind::All,
        vec![cond(
            ConditionField::Header("X-Processed".into()),
            ConditionOp::NotContains,
            "yes",
        )],
        vec![action(RuleActionKind::AddLabel, "needs-review")],
    );
    first.stop_after_match = true;
    let mut second = rule(
        RuleMatchKind::All,
        vec![cond(ConditionField::Subject, ConditionOp::Contains, "发票")],
        vec![action(RuleActionKind::AddLabel, "follow-up")],
    );
    second.priority = 1;
    let rules = [first, second];
    let trace = trace_rules(&rules, &c, false);
    assert_eq!(trace.len(), 1);
    assert_eq!(trace[0].1, RuleOutcome::WaitingForHeaders);
    assert!(apply_rules_with_headers(&rules, &c, false).is_empty());
    assert_eq!(
        apply_rules_with_headers(&rules, &c, true)[0].argument,
        "needs-review"
    );
}

#[test]
fn not_contains_requires_all_values_absent() {
    let mut c = ctx();
    c.to = vec!["a@x.com".to_owned(), "b@y.com".to_owned()];
    let condition = cond(ConditionField::To, ConditionOp::NotContains, "x.com");
    assert!(!condition_matches(&condition, &c));
    let condition2 = cond(ConditionField::To, ConditionOp::NotContains, "z.com");
    assert!(condition_matches(&condition2, &c));
}

#[test]
fn parse_rfc822_headers_unfolds_and_stops_at_body() {
    let raw = "From: a@b.com\r\nSubject: Hello\r\n  world\r\nList-Id: <list.example>\r\n\r\nbody";
    let headers = parse_rfc822_headers(raw);
    assert_eq!(
        headers,
        vec![
            ("From".to_owned(), "a@b.com".to_owned()),
            ("Subject".to_owned(), "Hello world".to_owned()),
            ("List-Id".to_owned(), "<list.example>".to_owned()),
        ]
    );
    assert_eq!(
        addresses_from_rfc822_header(
            &[
                ("To".to_owned(), "Alice <a@X.com>, b@y.com".to_owned()),
                ("Cc".to_owned(), "cc@z.com".to_owned()),
            ],
            "to"
        ),
        vec!["a@x.com".to_owned(), "b@y.com".to_owned()]
    );
}

#[test]
fn forward_loop_prevention() {
    let mut c = MessageMatchContext {
        from: "a@b.com".to_owned(),
        ..Default::default()
    };
    assert_eq!(
        evaluate_forward(&c, "fwd@x.com", 3, &[]),
        ForwardDecision::Allow
    );
    assert_eq!(
        evaluate_forward(&c, "fwd@x.com", 3, &["FWD@x.com".to_owned()]),
        ForwardDecision::SkippedDuplicate
    );
    c.headers = vec![
        (FORWARD_MARKER_HEADER.to_owned(), "1".to_owned()),
        (FORWARD_MARKER_HEADER.to_owned(), "2".to_owned()),
        (FORWARD_MARKER_HEADER.to_owned(), "3".to_owned()),
    ];
    assert_eq!(
        evaluate_forward(&c, "fwd@x.com", 3, &[]),
        ForwardDecision::BlockedHopLimit
    );
}

#[test]
fn system_mail_skipped_for_forward_and_vacation() {
    let c = MessageMatchContext {
        from: "list@b.com".to_owned(),
        headers: vec![("Auto-Submitted".to_owned(), "auto-replied".to_owned())],
        ..Default::default()
    };
    assert_eq!(
        evaluate_forward(&c, "x@y.com", 3, &[]),
        ForwardDecision::SkippedSystemMail
    );
    assert_eq!(
        evaluate_vacation(&c, true, false),
        VacationDecision::SkippedSystemMail
    );
}

#[test]
fn vacation_dedup_and_window() {
    let c = MessageMatchContext {
        from: "human@b.com".to_owned(),
        ..Default::default()
    };
    assert_eq!(evaluate_vacation(&c, true, false), VacationDecision::Reply);
    assert_eq!(
        evaluate_vacation(&c, true, true),
        VacationDecision::AlreadyReplied
    );
    assert_eq!(
        evaluate_vacation(&c, false, false),
        VacationDecision::OutOfWindow
    );
}

#[test]
fn compiles_rules_to_sieve() {
    let r = rule(
        RuleMatchKind::All,
        vec![cond(
            ConditionField::From,
            ConditionOp::Contains,
            "boss@work.com",
        )],
        vec![
            action(RuleActionKind::MoveToFolder, "Work"),
            action(RuleActionKind::Forward, "assistant@x.com"),
        ],
    );
    let script = compile_rules_to_sieve(&[r]);
    assert!(script.contains("require"));
    assert!(script.contains("\"fileinto\""));
    assert!(script.contains("\"copy\""));
    assert!(script.contains("header :contains \"from\" \"boss@work.com\""));
    assert!(script.contains("fileinto \"Work\";"));
    assert!(script.contains("redirect :copy \"assistant@x.com\";"));
}
