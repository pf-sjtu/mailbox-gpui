use super::*;

#[test]
fn builds_email_set_keyword_patch() {
    let request = build_email_set_keywords_request("acct", "M1", &["$seen"], &["$flagged"]);
    let arguments = &request.method_calls[0].arguments;
    let update = &arguments["update"]["M1"];
    assert_eq!(update["keywords/$seen"], serde_json::json!(true));
    assert_eq!(update["keywords/$flagged"], serde_json::json!(null));
}

#[test]
fn email_set_keyword_escapes_json_pointer() {
    // 含 / 与 ~ 的自定义 keyword 必须转义为 ~1 / ~0，否则被当成嵌套路径。
    let request = build_email_set_keywords_request("acct", "M1", &["proj/x", "a~b"], &[]);
    let update = &request.method_calls[0].arguments["update"]["M1"];
    assert_eq!(update["keywords/proj~1x"], serde_json::json!(true));
    assert_eq!(update["keywords/a~0b"], serde_json::json!(true));
}

#[test]
fn builds_email_move_and_submission() {
    let move_req = build_email_set_mailbox_request("acct", "M1", "MB9");
    assert_eq!(
        move_req.method_calls[0].arguments["update"]["M1"]["mailboxIds"]["MB9"],
        serde_json::json!(true)
    );
    let submit = build_email_submission_request("acct", "ID1", "M1");
    let create = &submit.method_calls[0].arguments["create"]["submission"];
    assert_eq!(create["identityId"], serde_json::json!("ID1"));
    assert_eq!(create["emailId"], serde_json::json!("M1"));
}

#[test]
fn parse_email_set_response_detects_rejection() {
    let ok = serde_json::json!({
        "methodResponses": [["Email/set", {"updated": {"M1": null}}, "email-set"]]
    });
    assert!(parse_email_set_response(&ok, "email-set", "M1").is_ok());
    let rejected = serde_json::json!({
        "methodResponses": [[
            "Email/set",
            {"notUpdated": {"M1": {"type": "forbidden"}}},
            "email-set"
        ]]
    });
    assert!(parse_email_set_response(&rejected, "email-set", "M1").is_err());
}

#[test]
fn jmap_capability_model_exposes_server_mail_features_without_push() {
    let capabilities = jmap_capabilities();

    assert_eq!(capabilities.protocol, ProtocolKind::Jmap);
    assert_eq!(capabilities.features.folders, FolderCapability::Server);
    assert_eq!(capabilities.features.flags, FlagCapability::LocalOnly);
    assert_eq!(capabilities.features.move_messages, MoveCapability::None);
    assert_eq!(capabilities.features.push, PushCapability::Poll);
    assert_eq!(capabilities.features.send, SendCapability::None);
}

#[test]
fn builds_jmap_request_with_mail_capability() {
    let request = jmap_request(vec![method_call("Email/query", json!({}), "q")]);
    let encoded = serde_json::to_value(request).expect("request serializes");

    assert_eq!(encoded["using"][0], JMAP_MAIL_CAPABILITY);
    assert_eq!(encoded["methodCalls"][0][0], "Email/query");
    assert_eq!(encoded["methodCalls"][0][2], "q");
}

#[test]
fn parses_mailbox_get_response_into_folders() {
    let response = json!({
        "methodResponses": [[
            "Mailbox/get",
            {
                "accountId": "acc",
                "state": "s1",
                "list": [
                    { "id": "mb1", "name": "Inbox", "role": "inbox", "sortOrder": 1 },
                    { "id": "mb2", "name": "Archive", "parentId": "mb1", "role": "archive" }
                ]
            },
            "mailboxes"
        ]]
    });
    let mailboxes = parse_mailbox_get_response(&response).expect("mailboxes parse");

    assert_eq!(mailboxes.len(), 2);
    assert_eq!(mailboxes[0].role.as_deref(), Some("inbox"));
    assert_eq!(mailboxes[1].parent_id.as_deref(), Some("mb1"));
}

#[test]
fn jmap_receipt_time_takes_precedence_over_sent_at() {
    let row = super::parse::parse_email(&json!({
        "id": "fixture", "receivedAt": "2024-01-01T00:30:00+08:00", "sentAt": "2025-04-01T10:00:00Z",
    })).unwrap();
    let envelope = jmap_email_to_envelope(Uuid::nil(), Uuid::nil(), &row);
    assert_eq!(envelope.date_epoch, Some(1_704_040_200));
}

#[test]
fn parses_email_query_and_get_responses() {
    let query = json!({
        "methodResponses": [[
            "Email/query",
            { "ids": ["e2", "e1"] },
            "email-query"
        ]]
    });
    let get = json!({
        "methodResponses": [[
            "Email/get",
            {
                "list": [{
                    "id": "e2",
                    "mailboxIds": { "mb1": true },
                    "keywords": { "$seen": true, "$flagged": true },
                    "from": [{ "name": "Alice", "email": "alice@example.com" }],
                    "subject": "Hello",
                    "preview": "Body",
                    "hasAttachment": true
                }]
            },
            "email-get"
        ]]
    });

    assert_eq!(
        parse_email_query_response(&query).expect("query parses"),
        vec!["e2".to_owned(), "e1".to_owned()]
    );
    let emails = parse_email_get_response(&get).expect("email get parses");
    assert_eq!(
        emails[0].from.as_ref().expect("from").address,
        "alice@example.com"
    );
    assert!(emails[0].keywords.contains(&"$flagged".to_owned()));
    assert!(emails[0].keywords.contains(&"$seen".to_owned()));
    assert!(emails[0].has_attachment);
}

#[test]
fn parses_changes_and_cannot_calculate_changes() {
    let changes = json!({
        "methodResponses": [[
            "Email/changes",
            {
                "oldState": "s1",
                "newState": "s2",
                "hasMoreChanges": true,
                "created": ["e3"],
                "updated": ["e2"],
                "destroyed": ["e1"]
            },
            "email-changes"
        ]]
    });
    let parsed = parse_changes_response(&changes, "email-changes").expect("changes parse");
    assert_eq!(parsed.new_state, "s2");
    assert!(parsed.has_more_changes);
    assert_eq!(parsed.created, vec!["e3"]);
    assert!(!parsed.cannot_calculate_changes);

    let cannot = json!({
        "methodResponses": [[
            "error",
            { "type": "cannotCalculateChanges" },
            "email-changes"
        ]]
    });
    let parsed = parse_changes_response(&cannot, "email-changes").expect("error parses");
    assert!(parsed.cannot_calculate_changes);
}

#[test]
fn maps_jmap_objects_to_stable_local_ids() {
    let account_id = Uuid::new_v4();
    let mailbox = JmapMailbox {
        id: "mb1".to_owned(),
        name: "Inbox".to_owned(),
        parent_id: None,
        role: Some("inbox".to_owned()),
        sort_order: 0,
    };
    let folder = jmap_mailbox_to_folder(account_id, &mailbox);
    let email = JmapEmail {
        date_epoch: None,
        id: "e1".to_owned(),
        mailbox_ids: vec!["mb1".to_owned()],
        keywords: vec!["$seen".to_owned()],
        from: Some(EmailAddress {
            display_name: Some("Alice".to_owned()),
            address: "alice@example.com".to_owned(),
        }),
        subject: "Hello".to_owned(),
        preview: "Body".to_owned(),
        has_attachment: false,
        message_ids: None,
        in_reply_to: None,
        references: None,
    };
    let envelope = jmap_email_to_envelope(account_id, folder.id, &email);

    assert_eq!(folder.special_use, Some(mailbox_core::SpecialUse::Inbox));
    assert_eq!(folder.id, jmap_folder_id(account_id, "mb1"));
    assert_eq!(envelope.id, jmap_message_id(account_id, "e1"));
    assert!(envelope.seen);
    assert!(!envelope.flagged);
}

#[test]
fn email_get_rfc_arrays_reach_the_envelope() {
    let response = json!({"methodResponses":[["Email/get",{"list":[{
        "id":"child","mailboxIds":{"inbox":true},"messageId":["child@example.test"],
        "inReplyTo":["parent@example.test"],"references":["ancestor@example.test","parent@example.test"]
    }]},"email-get"]]});
    let email = parse_email_get_response(&response).unwrap().remove(0);
    let envelope = jmap_email_to_envelope(Uuid::new_v4(), Uuid::new_v4(), &email);
    assert_eq!(
        envelope.rfc_message_id.as_deref(),
        Some("<child@example.test>")
    );
    assert_eq!(
        envelope.in_reply_to.as_deref(),
        Some("<parent@example.test>")
    );
}

#[tokio::test]
async fn email_get_network_requests_rfc_arrays_and_preserves_nullable_legacy_values() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        let mut chunk = [0u8; 1024];
        let end = loop {
            let read = tokio::io::AsyncReadExt::read(&mut stream, &mut chunk)
                .await
                .unwrap();
            assert!(read > 0);
            bytes.extend_from_slice(&chunk[..read]);
            if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                break end + 4;
            }
        };
        let len = std::str::from_utf8(&bytes[..end])
            .unwrap()
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse::<usize>().unwrap())
            })
            .unwrap();
        while bytes.len() < end + len {
            let read = tokio::io::AsyncReadExt::read(&mut stream, &mut chunk)
                .await
                .unwrap();
            assert!(read > 0);
            bytes.extend_from_slice(&chunk[..read]);
        }
        let request: Value = serde_json::from_slice(&bytes[end..end + len]).unwrap();
        let properties = request["methodCalls"][0][1]["properties"]
            .as_array()
            .unwrap();
        for key in ["messageId", "inReplyTo", "references"] {
            assert!(properties.contains(&json!(key)));
        }
        let body = json!({"methodResponses":[["Email/get",{"list":[{"id":"child","messageId":null,
                "references":["late@example.test"]}]},"email-get"]]})
        .to_string();
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        tokio::io::AsyncWriteExt::write_all(&mut stream, response.as_bytes())
            .await
            .unwrap();
    });
    let client = JmapClient::new(JmapConnectionConfig {
        account_id: Uuid::new_v4(),
        api_url: format!("http://{addr}/"),
        jmap_account_id: "synthetic".into(),
        timeout: Duration::from_secs(2),
    })
    .unwrap();
    let email = client
        .get_emails(
            &JmapAuth {
                access_token: "synthetic-only",
            },
            &["child".into()],
        )
        .await
        .unwrap()
        .remove(0);
    server.await.unwrap();
    assert!(email.message_ids.is_none());
    assert!(email.in_reply_to.is_none());
    assert_eq!(
        email.references_header().as_deref(),
        Some("<late@example.test>")
    );
    let legacy = parse_email(&json!({"id":"legacy"})).unwrap();
    assert!(legacy.references_header().is_none());
    assert!(parse_email(&json!({"id":"invalid","references":"not an array"})).is_err());
}
