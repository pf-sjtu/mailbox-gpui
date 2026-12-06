//! 邮件模板策略测试。

use std::collections::HashMap;

use mailbox_core::{ReadReceiptResponsePolicy, render_mail_template};

#[test]
fn renders_known_template_variables_and_reports_unknowns() {
    let variables = HashMap::from([
        ("name".to_owned(), "Alice".to_owned()),
        ("date".to_owned(), "2026-06-08".to_owned()),
    ]);

    let rendered = render_mail_template(
        "Hello {{ name }}",
        "Hi {{name}}, today is {{date}}. {{missing}}",
        Some("<p>{{name}}</p><p>{{missing}}</p>"),
        &variables,
    );

    assert_eq!(rendered.subject, "Hello Alice");
    assert_eq!(
        rendered.text_body,
        "Hi Alice, today is 2026-06-08. {{missing}}"
    );
    assert_eq!(
        rendered.html_body.as_deref(),
        Some("<p>Alice</p><p>{{missing}}</p>")
    );
    assert_eq!(rendered.unresolved_variables, vec!["missing"]);
}

#[test]
fn read_receipt_privacy_defaults_to_ask_every_time() {
    assert_eq!(
        ReadReceiptResponsePolicy::default(),
        ReadReceiptResponsePolicy::AskEveryTime
    );
}
