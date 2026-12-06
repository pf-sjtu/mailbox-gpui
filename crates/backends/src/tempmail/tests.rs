use super::*;

async fn receive_page_fixture(
    responses: Vec<(&'static str, serde_json::Value)>,
) -> (TempMailClient, tokio::task::JoinHandle<()>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server =
        tokio::spawn(async move {
            for (endpoint, value) in responses {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut chunk = [0; 1024];
                while !request.ends_with(b"\r\n\r\n") {
                    let read = socket.read(&mut chunk).await.unwrap();
                    assert!(read > 0 && request.len() < 8192);
                    request.extend_from_slice(&chunk[..read]);
                }
                assert!(request.starts_with(
                    format!("GET {endpoint}?limit=20&offset=0 HTTP/1.1\r\n").as_bytes()
                ));
                let body = value.to_string();
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });
    let client = TempMailClient::new(
        TempMailServiceConfig {
            worker_base_url: format!("http://{address}"),
        },
        reqwest::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_secs(2))
            .build()
            .unwrap(),
    );
    (client, server)
}

#[tokio::test]
async fn receive_page_rejects_a_malformed_full_sendbox_and_unusable_ids() {
    let mut rows: Vec<_> = (2..=20)
        .rev()
        .map(|id| serde_json::json!({"id": id}))
        .collect();
    rows.push(serde_json::json!({"id": null, "raw": "synthetic private fixture"}));
    let (client, server) = receive_page_fixture(vec![
        ("/api/sendbox", serde_json::json!({"items": rows})),
        (
            "/api/sendbox",
            serde_json::json!({"unsupported": [], "raw": "synthetic private fixture"}),
        ),
        ("/api/sendbox", serde_json::json!({"mails": [{"id": 0}]})),
        ("/api/mails", serde_json::json!({"data": [{"id": "-3"}]})),
    ])
    .await;

    for _ in 0..3 {
        let error = client.sendbox("synthetic-token", 20, 0).await.unwrap_err();
        assert!(
            matches!(&error, AppError::Validation { code, .. } if code == "TEMPMAIL_PAGE_INVALID")
        );
        assert!(!error.to_string().contains("synthetic private fixture"));
        assert!(!error.to_string().contains("synthetic-token"));
    }
    assert!(matches!(
        client.list_mails("synthetic-token", 20, 0).await,
        Err(AppError::Validation { code, .. }) if code == "TEMPMAIL_PAGE_INVALID"
    ));
    server.await.unwrap();
}

#[tokio::test]
async fn receive_page_preserves_supported_envelope_aliases_and_empty_pages() {
    let (client, server) = receive_page_fixture(vec![
        ("/api/mails", serde_json::json!({"data": [{"id": "42"}]})),
        ("/api/mails", serde_json::json!({"mails": []})),
        ("/api/sendbox", serde_json::json!({"items": [{"id": 23}]})),
        ("/api/sendbox", serde_json::json!({"data": []})),
    ])
    .await;
    assert_eq!(client.list_mails("fixture", 20, 0).await.unwrap()[0].id, 42);
    assert!(
        client
            .list_mails("fixture", 20, 0)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(client.sendbox("fixture", 20, 0).await.unwrap()[0].id, 23);
    assert!(client.sendbox("fixture", 20, 0).await.unwrap().is_empty());
    server.await.unwrap();
}

#[tokio::test]
async fn receive_error_distinguishes_jwt_and_inbox_body_timeout() {
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let mut sockets = Vec::new();
        for _ in 0..2 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = [0; 4096];
            assert!(socket.read(&mut request).await.unwrap() > 0);
            socket.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 200\r\nConnection: close\r\n\r\nprivate fixture",
            )
            .await
            .unwrap();
            // 保持响应体未结束，由客户端的总超时触发取消。
            sockets.push(socket);
        }
        std::future::pending::<()>().await;
    });
    let http = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_millis(300))
        .build()
        .unwrap();
    let client = TempMailClient::new(
        TempMailServiceConfig {
            worker_base_url: format!("http://{address}"),
        },
        http,
    );
    let inbox = client.list_mails("test-jwt", 20, 0).await.unwrap_err();
    let jwt = client
        .admin_show_password(1, "test-admin")
        .await
        .unwrap_err();
    server.abort();
    for (error, code) in [
        (inbox, "TEMPMAIL_INBOX_BODY_TIMEOUT"),
        (jwt, "TEMPMAIL_JWT_BODY_TIMEOUT"),
    ] {
        assert!(matches!(
            error,
            AppError::Network { code: ref actual, retryable: true, .. } if actual == code
        ));
        let text = error.to_string();
        for secret in ["127.0.0.1", "private fixture", "test-jwt", "test-admin"] {
            assert!(!text.contains(secret));
        }
    }
}

#[test]
fn strict_send_confirmation_does_not_promote_pending_or_unknown_to_success() {
    for status in ["pending", "unknown", "processing"] {
        let error = parse_send_result_strict(&serde_json::json!({"status": status})).unwrap_err();
        assert!(error.to_string().contains("TEMPMAIL_SEND_OUTCOME_UNKNOWN"));
    }
    for status in ["ok", "success", "sent", "accepted"] {
        assert!(parse_send_result_strict(&serde_json::json!({"status": status})).is_ok());
    }
    assert!(parse_send_result_strict(&serde_json::json!({"accepted": true})).is_ok());
    assert!(
        parse_send_result_strict(&serde_json::json!({"accepted": false}))
            .unwrap_err()
            .to_string()
            .contains("TEMPMAIL_SEND_REJECTED")
    );
}

#[test]
fn builds_new_address_body_omitting_empty() {
    assert_eq!(new_address_body(None, None), serde_json::json!({}));
    assert_eq!(
        new_address_body(Some("alice"), Some("ex.com")),
        serde_json::json!({"name": "alice", "domain": "ex.com"})
    );
    assert_eq!(new_address_body(Some("  "), None), serde_json::json!({}));
}

#[test]
fn parses_settings_domains() {
    let value = serde_json::json!({
        "domains": [{"label": "A", "value": "a.com"}, {"label": "B", "value": "b.com"}],
        "version": "1.2.3"
    });
    let settings = parse_settings(&value);
    assert_eq!(settings.domains, vec!["a.com", "b.com"]);
    assert_eq!(settings.version.as_deref(), Some("1.2.3"));
}

#[test]
fn parses_mails_with_server_codes() {
    let value = serde_json::json!({
        "results": [{
            "id": 7,
            "source": "noreply@svc.com",
            "address": "x@a.com",
            "subject": "Your code",
            "raw": "...",
            "created_at": "2026-06-09",
            "metadata": {"ai_extract_data": {"codes": ["123456"]}}
        }],
        "count": 1
    });
    let mails = parse_mails(&value);
    assert_eq!(mails.len(), 1);
    assert_eq!(mails[0].id, 7);
    assert_eq!(mails[0].server_codes, vec!["123456"]);
}

#[test]
fn parses_ai_extract_string_metadata() {
    let value = serde_json::json!({
        "results": [{
            "id": 9,
            "source": "a@b.com",
            "address": "t@x.com",
            "subject": "",
            "raw": "Subject: Hello\r\n\r\nbody",
            "created_at": "2026-07-09",
            "metadata": "{\"ai_extract\":{\"type\":\"auth_code\",\"result\":\"867031\",\"result_text\":\"Your authentication code\"},\"extracted_at\":\"2026-07-08T00:51:44.432Z\"}"
        }]
    });
    let mails = parse_mails(&value);
    assert_eq!(mails[0].server_codes, vec!["867031"]);
    assert_eq!(mails[0].ai_extracts.len(), 1);
    assert_eq!(mails[0].ai_extracts[0].kind, "auth_code");
    assert_eq!(mails[0].ai_extracts[0].value, "867031");
    assert_eq!(
        mails[0].ai_extracts[0].label.as_deref(),
        Some("Your authentication code")
    );
    assert_eq!(mails[0].subject, "Hello");
}

#[test]
fn fills_subject_from_raw_headers_when_json_subject_empty() {
    let raw = "From: Alice <alice@example.com>\r\nSubject: Hello from raw\r\n\r\nBody line\r\n";
    let value = serde_json::json!({
        "results": [{
            "id": 1,
            "source": "",
            "address": "tmp@ex.com",
            "subject": "",
            "raw": raw,
            "created_at": "2026-07-09"
        }]
    });
    let mails = parse_mails(&value);
    assert_eq!(mails.len(), 1);
    assert_eq!(mails[0].subject, "Hello from raw");
    assert!(mails[0].source.contains("alice@example.com"));
}

#[test]
fn parses_mails_with_string_id_and_domains_as_strings() {
    let mails = parse_mails(&serde_json::json!({
        "results": [{
            "id": "42",
            "source": "a@b.com",
            "address": "x@a.com",
            "subject": "Hi",
            "raw": "Body",
            "created_at": "2026-07-09"
        }]
    }));
    assert_eq!(mails.len(), 1);
    assert_eq!(mails[0].id, 42);

    let settings = parse_settings(&serde_json::json!({
        "domains": ["cf-mail.example.com"],
        "defaultDomains": ["cf-mail.example.com"],
        "version": "v1.10.0"
    }));
    assert_eq!(settings.domains, vec!["cf-mail.example.com"]);
    assert_eq!(settings.version.as_deref(), Some("v1.10.0"));
}

#[test]
fn parses_mail_detail_and_sendbox() {
    let detail = serde_json::json!({
        "mail": {
            "id": 9,
            "source": "from@example.com",
            "address": "tmp@example.com",
            "subject": "Hello",
            "raw": "Body",
            "created_at": "2026-07-07"
        }
    });
    let mail = parse_mail_detail(&detail).expect("mail detail");
    assert_eq!(mail.id, 9);
    assert_eq!(mail.raw, "Body");

    let sendbox = parse_sendbox(&serde_json::json!({
        "results": [{
            "id": 3,
            "to_mail": "me@example.com",
            "to_name": "Me",
            "subject": "Re: Hello",
            "created_at": "2026-07-07",
            "status": "sent"
        }]
    }));
    assert_eq!(sendbox.len(), 1);
    assert_eq!(sendbox[0].to_mail, "me@example.com");

    // 上游真实形态：字段在 raw JSON 字符串内
    let nested = parse_sendbox(&serde_json::json!({
        "results": [{
            "id": 11,
            "address": "smart@cf-mail.example",
            "raw": "{\"version\":\"v2\",\"from_name\":\"A\",\"to_name\":\"\",\"to_mail\":\"support@openai.com\",\"subject\":\"Re: Case\",\"content\":\"Hello body\",\"is_html\":false}",
            "created_at": "2026-07-04 14:03:17"
        }],
        "count": 1
    }));
    assert_eq!(nested.len(), 1);
    assert_eq!(nested[0].to_mail, "support@openai.com");
    assert_eq!(nested[0].subject, "Re: Case");
    assert_eq!(nested[0].content.as_deref(), Some("Hello body"));
    assert_eq!(nested[0].is_html, Some(false));
}

#[test]
fn parses_admin_users_address_variants() {
    let users = parse_admin_users(&serde_json::json!({
        "results": [
            {"id": 11, "address": "first@tmp.example", "created_at": "2026-07-07"},
            {"user_id": 12, "email": "second@tmp.example", "createdAt": "2026-07-08"},
            {"id": 13, "mail": "third@tmp.example"},
            {"id": 14, "address": "not-an-email"}
        ],
        "count": 4
    }));
    assert_eq!(users.len(), 3);
    assert_eq!(users[0].id, Some(11));
    assert_eq!(users[1].address, "second@tmp.example");
    assert_eq!(users[1].created_at.as_deref(), Some("2026-07-08"));
    assert_eq!(users[2].address, "third@tmp.example");
}

#[test]
fn parses_admin_addresses_with_counts() {
    let addresses = parse_admin_addresses(&serde_json::json!({
        "results": [
            {
                "id": 21,
                "name": "first@tmp.example",
                "created_at": "2026-07-07",
                "updated_at": "2026-07-08",
                "mail_count": 3,
                "send_count": 2,
                "source_meta": "admin"
            },
            {"id": 22, "address": "second@tmp.example", "mail_count": 0},
            {"id": 23, "name": "not-an-email"}
        ],
        "count": 3
    }));
    assert_eq!(addresses.len(), 2);
    assert_eq!(addresses[0].id, 21);
    assert_eq!(addresses[0].address, "first@tmp.example");
    assert_eq!(addresses[0].mail_count, 3);
    assert_eq!(addresses[0].send_count, 2);
    assert_eq!(addresses[0].source_meta.as_deref(), Some("admin"));
    assert_eq!(addresses[1].address, "second@tmp.example");
}

#[test]
fn parses_address_senders() {
    let rows = parse_address_senders(&serde_json::json!({
        "results": [
            {"id": 2, "address": "a@cf-mail.example", "balance": 0, "enabled": 0},
            {"id": 3, "address": "b@cf-mail.example", "balance": 9, "enabled": true}
        ],
        "count": 2
    }));
    assert_eq!(rows.len(), 2);
    assert!(!rows[0].enabled);
    assert_eq!(rows[0].balance, 0);
    assert!(rows[1].enabled);
    assert_eq!(rows[1].balance, 9);
}

#[test]
fn builds_send_mail_body() {
    let body = send_mail_body(&TempMailSendRequest {
        from_name: None,
        to_name: Some("Me".to_owned()),
        to_mail: "me@example.com".to_owned(),
        subject: "Hi".to_owned(),
        is_html: false,
        content: "Body".to_owned(),
    });
    assert_eq!(
        body,
        serde_json::json!({
            "to_name": "Me",
            "to_mail": "me@example.com",
            "subject": "Hi",
            "is_html": false,
            "content": "Body"
        })
    );
}

#[test]
fn extracts_codes_near_keyword() {
    assert_eq!(
        extract_verification_codes("您的验证码是 482913，10分钟内有效"),
        vec!["482913"]
    );
    assert_eq!(
        extract_verification_codes("Your verification code: A1B2C3"),
        vec!["A1B2C3"]
    );
}

#[test]
fn falls_back_to_numeric_codes_without_keyword() {
    // 无关键词时只取纯数字 4-8 位。
    assert_eq!(
        extract_verification_codes("Order 12345 shipped"),
        vec!["12345"]
    );
    // 纯字母数字但无关键词不误报。
    assert!(extract_verification_codes("ref AB12CD now").is_empty());
}

#[test]
fn keyword_match_is_word_bounded_not_substring() {
    // "barcode"/"decode" 含子串 code 但非整词，不应触发字母数字串收集。
    assert!(extract_verification_codes("Scan the barcode AB12CD").is_empty());
    assert!(extract_verification_codes("decode the value XY99ZZ").is_empty());
    // 整词 code/passcode 仍正常命中。
    assert_eq!(
        extract_verification_codes("Your code is A1B2C3"),
        vec!["A1B2C3"]
    );
    assert_eq!(
        extract_verification_codes("passcode: Z9Y8X7"),
        vec!["Z9Y8X7"]
    );
}

#[test]
fn parse_send_result_does_not_treat_business_failure_as_ok() {
    let failed = parse_send_result(&serde_json::json!({
        "success": false,
        "message": "no balance"
    }));
    assert!(!failed.is_success());
    assert_eq!(failed.status, "failed");
    assert_eq!(failed.message.as_deref(), Some("no balance"));
    assert!(
        parse_send_result_strict(&serde_json::json!({"ok": false, "error": "denied"})).is_err()
    );

    let ok = parse_send_result(&serde_json::json!({"success": true, "saved": true}));
    assert!(ok.is_success());
    assert_eq!(ok.status, "ok");

    let empty = parse_send_result(&serde_json::json!({}));
    assert!(!empty.is_success());
    assert!(parse_send_result_strict(&serde_json::json!({})).is_err());
}
