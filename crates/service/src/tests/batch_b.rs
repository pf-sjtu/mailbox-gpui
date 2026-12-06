use super::*;

#[test]
fn compose_uses_persisted_smtp_username_for_auth() {
    let account = Account {
        id: Uuid::new_v4(),
        email: "exampleuser@example.com".to_owned(),
        display_name: "Corporate".to_owned(),
        protocol: mailbox_core::ProtocolKind::Exchange,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let server_config = AccountServerConfig {
        account_id: account.id,
        source: "manual".to_owned(),
        domain: "example.com".to_owned(),
        incoming: MailServerPreset {
            host: "mail.example.com".to_owned(),
            port: 993,
            security: SocketSecurity::Ssl,
        },
        outgoing: MailServerPreset {
            host: "mail.example.com".to_owned(),
            port: 465,
            security: SocketSecurity::Ssl,
        },
        auth_hint: "app_password".to_owned(),
        incoming_username: Some(r"DOMAIN\exampleuser".to_owned()),
        outgoing_username: Some(r"DOMAIN\exampleuser".to_owned()),
    };

    let auth = smtp_auth_for_account(&account, &server_config, "secret");

    assert_eq!(auth.username, r"DOMAIN\exampleuser");
    assert_eq!(auth.secret, "secret");
}

#[test]
fn compose_request_decodes_base64_attachments() {
    let account = Account {
        id: Uuid::new_v4(),
        email: "sender@example.com".to_owned(),
        display_name: "Sender".to_owned(),
        protocol: mailbox_core::ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let identity = Identity {
        id: Uuid::new_v4(),
        account_id: account.id,
        display_name: "Sender".to_owned(),
        reply_to: None,
        signature_id: None,
        is_default: true,
    };
    let request = ComposeSendRequestDto {
        send_intent_id: None,
        confirm_previous_not_sent: false,
        check_intent_only: false,
        apply_signature: None,
        account_id: account.id.to_string(),
        identity_id: None,
        to: vec![ComposeAddressDto {
            display_name: None,
            address: "alice@example.com".to_owned(),
        }],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: "Subject".to_owned(),
        text_body: "Body".to_owned(),
        compose_edit: None,
        html_body: None,
        attachments: vec![ComposeAttachmentDto {
            filename: "report.txt".to_owned(),
            mime_type: "text/plain".to_owned(),
            content_base64: Some(BASE64_STANDARD.encode(b"quarterly report")),
            staged_id: None,
        }],
        request_read_receipt: true,
        draft_message_id: None,
    };

    let draft = request
        .into_outbound_message(&account, &identity)
        .expect("request converts");

    assert_eq!(draft.attachments.len(), 1);
    assert_eq!(draft.attachments[0].filename, "report.txt");
    assert_eq!(draft.attachments[0].mime_type, "text/plain");
    assert_eq!(draft.attachments[0].content, b"quarterly report");
    assert!(draft.request_read_receipt);
}

#[test]
fn compose_staged_attachment_accepts_handle_wire_and_rejects_missing_stage() {
    let attachment = serde_json::from_value::<ComposeAttachmentDto>(serde_json::json!({
        "filename": "report.txt",
        "mime_type": "text/plain",
        "staged_id": Uuid::new_v4(),
    }))
    .expect("handle is a valid attachment DTO");
    let error = attachment.into_outbound_attachment().unwrap_err();
    assert!(error.contains("COMPOSE_ATTACHMENT_UNAVAILABLE"), "{error}");
}

#[test]
fn compose_send_blocks_attachments_above_direct_limit() {
    let mut draft = outbound_for_test("sender@example.com");
    draft.attachments.push(OutboundAttachment {
        filename: "large.bin".to_owned(),
        mime_type: "application/octet-stream".to_owned(),
        content: vec![0; 21],
    });

    assert!(matches!(
        validate_direct_attachment_policy(
            &draft,
            mailbox_core::LargeAttachmentPolicy {
                warning_threshold_bytes: 10,
                hard_limit_bytes: 20,
            }
        ),
        Err(AppError::Validation { code, .. }) if code == "LARGE_ATTACHMENT_TRANSFER_REQUIRED"
    ));
}

#[test]
fn smtp_path_helper_rejects_temp_email() {
    let account = Account {
        id: Uuid::parse_str("82548c88-7d01-593e-ad1a-7446eb202d61").expect("uuid"),
        email: "fixture-address@example.com".to_owned(),
        display_name: "Temp".to_owned(),
        protocol: ProtocolKind::TempEmail,
        auth_type: AuthType::Password,
        status: AccountStatus::Active,
    };
    // SMTP helper 仍拒绝；compose_send 会提前分流到 temp_mail_send。
    assert!(require_smtp_compose_account(&account).is_err());
}

#[test]
fn compose_send_via_temp_mail_validates_single_recipient_and_no_attachments() {
    let account = Account {
        id: Uuid::new_v4(),
        email: "temp@example.com".to_owned(),
        display_name: "Temp".to_owned(),
        protocol: ProtocolKind::TempEmail,
        auth_type: AuthType::Password,
        status: AccountStatus::Active,
    };
    let multi = ComposeSendRequestDto {
        send_intent_id: None,
        confirm_previous_not_sent: false,
        check_intent_only: false,
        apply_signature: None,
        account_id: account.id.to_string(),
        identity_id: None,
        to: vec![
            ComposeAddressDto {
                display_name: None,
                address: "a@example.com".to_owned(),
            },
            ComposeAddressDto {
                display_name: None,
                address: "b@example.com".to_owned(),
            },
        ],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: "hi".to_owned(),
        text_body: "body".to_owned(),
        compose_edit: None,
        html_body: None,
        attachments: Vec::new(),
        request_read_receipt: false,
        draft_message_id: None,
    };
    let err = crate::platform::block_on(compose_send_via_temp_mail(account.id, &account, multi))
        .expect_err("multi recipient rejected");
    assert!(err.contains("单个收件人"), "{err}");

    let with_attach = ComposeSendRequestDto {
        send_intent_id: None,
        confirm_previous_not_sent: false,
        check_intent_only: false,
        apply_signature: None,
        account_id: account.id.to_string(),
        identity_id: None,
        to: vec![ComposeAddressDto {
            display_name: None,
            address: "a@example.com".to_owned(),
        }],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: "hi".to_owned(),
        text_body: "body".to_owned(),
        compose_edit: None,
        html_body: None,
        attachments: vec![ComposeAttachmentDto {
            filename: "a.txt".to_owned(),
            mime_type: "text/plain".to_owned(),
            content_base64: Some("YQ==".to_owned()),
            staged_id: None,
        }],
        request_read_receipt: false,
        draft_message_id: None,
    };
    let err = crate::platform::block_on(compose_send_via_temp_mail(
        account.id,
        &account,
        with_attach,
    ))
    .expect_err("attachments rejected");
    assert!(err.contains("附件"), "{err}");
}

#[test]
fn compose_allows_imap_smtp_for_smtp_path() {
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::Password,
        status: AccountStatus::Active,
    };
    require_smtp_compose_account(&account).expect("imap/smtp allowed");
}

#[test]
fn load_or_infer_server_config_rejects_temp_email() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = Account {
        id: Uuid::parse_str("82548c88-7d01-593e-ad1a-7446eb202d61").expect("uuid"),
        email: "fixture-address@example.com".to_owned(),
        display_name: "Temp".to_owned(),
        protocol: ProtocolKind::TempEmail,
        auth_type: AuthType::Password,
        status: AccountStatus::Active,
    };
    store.insert_account(&account).expect("insert account");
    let err = crate::sync_commands::load_or_infer_server_config(&store, &account)
        .expect_err("temp email has no IMAP server config");
    assert!(
        err.contains("临时邮箱") || err.contains("TempEmail"),
        "unexpected error: {err}"
    );
}

#[test]
fn temp_email_pin_creates_inbox_and_sent_folders() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = Account {
        id: Uuid::new_v4(),
        email: "pinned-temp@example.com".to_owned(),
        display_name: "Pinned Temp".to_owned(),
        protocol: ProtocolKind::TempEmail,
        auth_type: AuthType::Password,
        status: AccountStatus::Active,
    };
    store.insert_account(&account).expect("insert account");
    let (inbox, sent) = ensure_temp_mail_folders(&store, account.id).expect("folders");
    assert_eq!(inbox.special_use, Some(SpecialUse::Inbox));
    assert_eq!(sent.special_use, Some(SpecialUse::Sent));
    assert!(inbox.subscribed);
    assert!(sent.subscribed);
    // 幂等：再调一次应复用同一 folder id
    let (inbox2, sent2) = ensure_temp_mail_folders(&store, account.id).expect("folders again");
    assert_eq!(inbox.id, inbox2.id);
    assert_eq!(sent.id, sent2.id);
}
