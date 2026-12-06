use super::*;

#[test]
fn mime_builder_creates_multipart_alternative_without_bcc_header() {
    let raw =
        build_mime_message(&outbound_message(Some("<p>Hello</p>"))).expect("mime message builds");
    let text = String::from_utf8(raw).expect("message is utf8 enough for headers");

    assert!(text.contains("multipart/alternative"));
    assert!(text.contains("Subject: Hello"));
    assert!(text.contains("To:"));
    assert!(text.contains("alice@example.com"));
    assert!(text.contains("Cc:"));
    assert!(text.contains("bob@example.com"));
    assert!(!text.contains("Bcc:"));
}

#[test]
fn generated_rfc822_message_id_is_bracketed_local_uuid() {
    let id = generate_rfc822_message_id();
    assert!(id.starts_with('<'));
    assert!(id.ends_with("@mailbox.local>"));
    assert!(!id.contains("<<"));
}

#[test]
fn message_id_header_is_not_double_bracketed() {
    let raw = build_mime_message_with_id(&outbound_message(None), "<abc-123@mailbox.local>")
        .expect("mime message builds");
    let text = String::from_utf8(raw).expect("message is utf8 enough for headers");

    assert!(
        text.contains("Message-ID: <abc-123@mailbox.local>"),
        "Message-ID 应为单层尖括号，实际报文：{text}"
    );
    assert!(
        !text.contains("<<"),
        "Message-ID 不得出现双尖括号，实际报文：{text}"
    );
}

#[test]
fn outbound_message_requires_at_least_one_recipient() {
    let mut draft = outbound_message(None);
    draft.to.clear();
    draft.cc.clear();
    draft.bcc.clear();

    assert!(matches!(
        build_mime_message(&draft),
        Err(AppError::Validation { code, .. }) if code == "SMTP_RECIPIENTS_EMPTY"
    ));
}

#[test]
fn smtp_envelope_includes_bcc_recipients() {
    let envelope = smtp_envelope(&outbound_message(None)).expect("envelope builds");

    assert_eq!(envelope.to().len(), 3);
}

#[test]
fn mime_builder_includes_attachments() {
    let mut draft = outbound_message(None);
    draft.attachments.push(crate::OutboundAttachment {
        filename: "report.txt".to_owned(),
        mime_type: "text/plain".to_owned(),
        content: b"quarterly report".to_vec(),
    });

    let raw = build_mime_message(&draft).expect("mime message builds");
    let text = String::from_utf8(raw).expect("message is utf8 enough for test");

    assert!(text.contains("multipart/mixed"));
    assert!(text.contains("report.txt"));
    assert!(text.contains("quarterly report"));
}

#[test]
fn mime_builder_adds_read_receipt_header_only_when_requested() {
    let mut draft = outbound_message(None);
    let raw = build_mime_message(&draft).expect("mime message builds");
    let text = String::from_utf8(raw).expect("message is utf8 enough for test");
    assert!(!text.contains("Disposition-Notification-To:"));

    draft.request_read_receipt = true;
    let raw = build_mime_message(&draft).expect("mime message builds");
    let text = String::from_utf8(raw).expect("message is utf8 enough for test");
    assert!(text.contains("Disposition-Notification-To: user@example.com"));
}

#[tokio::test]
async fn smtp_backend_exposes_send_capability_only() {
    let backend = SmtpBackend::new(
        SmtpClient::new(SmtpConnectionConfig {
            host: "smtp.example.com".to_owned(),
            port: 465,
            security: SocketSecurity::Ssl,
            timeout: Duration::from_secs(30),
        }),
        SmtpBackendAuth {
            username: "user@example.com".to_owned(),
            secret: "secret".to_owned(),
        },
    );

    assert_eq!(backend.capabilities().features.send, SendCapability::Smtp);
    assert!(matches!(
        backend.list_folders().await,
        Err(AppError::Validation { code, .. }) if code == "SMTP_LIST_FOLDERS_UNSUPPORTED"
    ));
}

fn outbound_message(html_body: Option<&str>) -> OutboundMessage {
    OutboundMessage {
        from: EmailAddress {
            display_name: Some("User".to_owned()),
            address: "user@example.com".to_owned(),
        },
        to: vec![EmailAddress {
            display_name: Some("Alice".to_owned()),
            address: "alice@example.com".to_owned(),
        }],
        cc: vec![EmailAddress {
            display_name: Some("Bob".to_owned()),
            address: "bob@example.com".to_owned(),
        }],
        bcc: vec![EmailAddress {
            display_name: Some("Carol".to_owned()),
            address: "carol@example.com".to_owned(),
        }],
        subject: "Hello".to_owned(),
        text_body: "Hello".to_owned(),
        html_body: html_body.map(str::to_owned),
        attachments: Vec::new(),
        request_read_receipt: false,
        extra_headers: Vec::new(),
    }
}

#[test]
fn extra_headers_written_into_mime() {
    let mut draft = outbound_message(None);
    draft.extra_headers = vec![("X-Mailbox-Forwarded".to_owned(), "1".to_owned())];
    let raw = build_mime_message(&draft).expect("mime builds");
    let text = String::from_utf8_lossy(&raw);
    assert!(text.contains("X-Mailbox-Forwarded"));
}
