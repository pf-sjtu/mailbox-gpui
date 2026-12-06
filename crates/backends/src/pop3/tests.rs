use super::*;

#[test]
fn parses_single_line_positive_and_negative_responses() {
    assert_eq!(
        parse_single_line_response("+OK mailbox locked\r\n").expect("ok parses"),
        "mailbox locked"
    );
    assert!(matches!(
        parse_single_line_response("-ERR invalid login\r\n"),
        Err(AppError::Auth { code, .. }) if code == "POP3_NEGATIVE_RESPONSE"
    ));
}

#[test]
fn parses_multiline_response_with_dot_stuffing() {
    let lines = vec![
        "first".to_owned(),
        "..starts-with-dot".to_owned(),
        ".".to_owned(),
    ];
    let parsed = parse_multiline_response_lines(&lines).expect("multiline parses");

    assert_eq!(parsed, vec!["first", ".starts-with-dot"]);
}

#[test]
fn parses_uidl_and_list_metadata() {
    let metas = merge_uidl_and_list(
        &["1 uid-a".to_owned(), "2 uid-b".to_owned()],
        &["1 120".to_owned(), "2 240".to_owned()],
    )
    .expect("metadata merges");

    assert_eq!(
        metas,
        vec![
            Pop3MessageMeta {
                number: 1,
                uidl: "uid-a".to_owned(),
                size: Some(120),
            },
            Pop3MessageMeta {
                number: 2,
                uidl: "uid-b".to_owned(),
                size: Some(240),
            },
        ]
    );
}

#[test]
fn pop3_capability_model_is_single_inbox_polling_read_only() {
    let capabilities = pop3_capabilities();

    assert_eq!(capabilities.protocol, ProtocolKind::Pop3Smtp);
    assert_eq!(capabilities.features.folders, FolderCapability::None);
    assert_eq!(capabilities.features.flags, FlagCapability::LocalOnly);
    assert_eq!(capabilities.features.move_messages, MoveCapability::None);
    assert_eq!(capabilities.features.push, PushCapability::Poll);
    assert_eq!(capabilities.features.send, SendCapability::None);
}

#[test]
fn pop3_backend_exposes_synthetic_inbox_and_stable_message_ids() {
    let account_id = Uuid::new_v4();
    let backend = Pop3Backend::new(
        Pop3Client::new(Pop3ConnectionConfig {
            account_id,
            host: "pop.example.com".to_owned(),
            port: 995,
            security: SocketSecurity::Ssl,
            timeout: Duration::from_secs(3),
        }),
        Pop3BackendAuth {
            username: "user@example.com".to_owned(),
            secret: "secret".to_owned(),
        },
    );
    let folder = pop3_inbox_folder(account_id, backend.inbox_id);
    let envelope = pop3_envelope_from_raw(
        account_id,
        folder.id,
        "uid-a",
        "From: Alice <alice@example.com>\r\nSubject: Hello\r\n\r\nBody text",
    );

    assert_eq!(folder.path, "INBOX");
    assert_eq!(folder.special_use, Some(SpecialUse::Inbox));
    assert_eq!(envelope.id, pop3_message_id(account_id, folder.id, "uid-a"));
    assert_eq!(envelope.from.address, "alice@example.com");
    assert_eq!(envelope.subject, "Hello");
}

#[test]
fn pop3_envelope_decodes_rfc2047_gb18030_date_and_threading_headers() {
    use base64::Engine as _;

    let (name_bytes, _, _) = encoding_rs::GB18030.encode("张三");
    let (subj_bytes, _, _) = encoding_rs::GB18030.encode("季度对账单");
    let name_b64 = base64::engine::general_purpose::STANDARD.encode(name_bytes.as_ref());
    let subj_b64 = base64::engine::general_purpose::STANDARD.encode(subj_bytes.as_ref());
    let raw = format!(
        "From: =?GB18030?B?{name_b64}?= <zhangsan@example.com>\r\n\
         Subject: =?GB18030?B?{subj_b64}?=\r\n\
         Date: Tue, 1 Apr 2025 18:00:00 +0800\r\n\
         Message-ID: <msg-100@example.com>\r\n\
         In-Reply-To: <msg-099@example.com>\r\n\r\n"
    );

    let account_id = Uuid::new_v4();
    let folder_id = Uuid::new_v4();
    let envelope = pop3_envelope_from_raw(account_id, folder_id, "uid-gb", &raw);

    assert_eq!(envelope.from.display_name.as_deref(), Some("张三"));
    assert_eq!(envelope.from.address, "zhangsan@example.com");
    assert_eq!(envelope.subject, "季度对账单");
    assert_eq!(envelope.date_epoch, Some(1_743_501_600));
    assert_eq!(
        envelope.rfc_message_id.as_deref(),
        Some("<msg-100@example.com>")
    );
    assert_eq!(
        envelope.in_reply_to.as_deref(),
        Some("<msg-099@example.com>")
    );
}

async fn renumbering_backend() -> (Pop3Backend, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let fixture = tokio::spawn(async move {
        let mut session_count = 0;
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            session_count += 1;
            let correct_number = if session_count == 1 { "2" } else { "1" };
            let mut connection = BufReader::new(stream);
            connection
                .get_mut()
                .write_all(b"+OK fixture\r\n")
                .await
                .unwrap();
            let mut line = String::new();
            loop {
                line.clear();
                if connection.read_line(&mut line).await.unwrap() == 0 {
                    break;
                }
                let command: Vec<_> = line.split_whitespace().collect();
                let response = match command.as_slice() {
                    ["USER" | "PASS", _] | ["QUIT"] => "+OK\r\n".to_owned(),
                    ["UIDL"] => format!("+OK\r\n{correct_number} target-uidl\r\n.\r\n"),
                    ["LIST"] => format!("+OK\r\n{correct_number} 84\r\n.\r\n"),
                    ["TOP", number, "0"] | ["RETR", number] => {
                        let marker = if *number == correct_number {
                            "target"
                        } else {
                            "decoy"
                        };
                        format!(
                            "+OK\r\nFrom: fixture@example.test\r\nSubject: {marker}\r\n\r\n{marker} body\r\n.\r\n"
                        )
                    }
                    _ => panic!("夹具不接受此命令：{line}"),
                };
                connection
                    .get_mut()
                    .write_all(response.as_bytes())
                    .await
                    .unwrap();
                if command == ["QUIT"] {
                    break;
                }
            }
        }
    });
    let mut client = Pop3Client::new(Pop3ConnectionConfig {
        account_id: Uuid::new_v4(),
        host: "127.0.0.1".to_owned(),
        port,
        security: SocketSecurity::Ssl,
        timeout: Duration::from_secs(3),
    });
    client.loopback_fixture = true;
    (
        Pop3Backend::new(
            client,
            Pop3BackendAuth {
                username: "fixture".to_owned(),
                secret: "fixture".to_owned(),
            },
        ),
        fixture,
    )
}

#[tokio::test]
async fn uidl_body_uses_the_same_session_as_message_number_resolution() {
    let (backend, fixture) = renumbering_backend().await;
    let id = pop3_message_id(
        backend.client.config.account_id,
        backend.inbox_id,
        "target-uidl",
    );
    let body = backend.fetch_message_body(id).await;
    fixture.abort();
    assert!(
        String::from_utf8(body.unwrap())
            .unwrap()
            .contains("target body")
    );
}

#[tokio::test]
async fn snapshot_headers_are_read_in_the_session_that_identified_the_uidl() {
    let (backend, fixture) = renumbering_backend().await;
    let messages = backend.fetch_envelopes(backend.inbox_id, 0, 1).await;
    fixture.abort();
    assert_eq!(messages.unwrap()[0].subject, "target");
}
