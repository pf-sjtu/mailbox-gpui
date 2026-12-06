//! 发信签名策略测试。

use mailbox_core::{Signature, apply_signature_to_body};
use uuid::Uuid;

#[test]
fn applies_text_and_html_signature_to_body() {
    let signature = Signature {
        id: Uuid::new_v4(),
        account_id: Uuid::new_v4(),
        name: "Work".to_owned(),
        text_body: "-- \nUser".to_owned(),
        html_body: Some("<p>--<br>User</p>".to_owned()),
    };

    let body = apply_signature_to_body("Hello", Some("<p>Hello</p>"), Some(&signature));

    assert_eq!(body.text_body, "Hello\n\n-- \nUser");
    assert_eq!(
        body.html_body.as_deref(),
        Some("<p>Hello</p><p>--<br>User</p>")
    );
}
