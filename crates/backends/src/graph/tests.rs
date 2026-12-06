use super::*;

fn account() -> AccountId {
    Uuid::nil()
}

#[test]
fn derives_stable_local_ids() {
    let a = graph_message_id(account(), "AAMk123");
    let b = graph_message_id(account(), "AAMk123");
    let c = graph_message_id(account(), "AAMk999");
    assert_eq!(a, b);
    assert_ne!(a, c);
}

#[test]
fn parses_folders_with_special_use() {
    let value = json!({
        "value": [
            {"id": "inbox", "displayName": "Inbox"},
            {"id": "AAMkArchive", "displayName": "已存放", "wellKnownName": "archive"},
            {"id": "AAMkBin", "displayName": "Discarded items", "wellKnownName": "deleteditems"},
            {"id": "AAMkJunk", "displayName": "Quarantine", "wellKnownName": "junkemail"},
            {"id": "AAMkOrdinary", "displayName": "Trash"}
        ]
    });
    let folders = parse_folders(account(), &value).unwrap();
    assert_eq!(folders.len(), 5);
    assert_eq!(folders[0].special_use, Some(SpecialUse::Inbox));
    assert_eq!(folders[1].special_use, Some(SpecialUse::Archive));
    assert_eq!(folders[2].special_use, Some(SpecialUse::Trash));
    assert_eq!(folders[3].special_use, Some(SpecialUse::Junk));
    assert_eq!(folders[4].special_use, None);
}

#[test]
fn graph_receipt_time_takes_precedence_over_mail_date() {
    let value = json!({"value": [
        {"id": "received", "receivedDateTime": "2024-01-01T00:30:00+08:00",
         "internetMessageHeaders": [{"name": "Date", "value": "Tue, 1 Apr 2025 10:00:00 +0000"}]},
        {"id": "header", "internetMessageHeaders": [{"name": "date", "value": "Tue, 1 Apr 2025 10:00:00 +0000"}]},
        {"id": "missing"}
    ]});
    let rows = parse_messages(account(), graph_folder_id(account(), "inbox"), &value).unwrap();
    assert_eq!(
        rows.iter().map(|row| row.date_epoch).collect::<Vec<_>>(),
        [Some(1_704_040_200), Some(1_743_501_600), None]
    );
}

#[test]
fn parses_messages_fields() {
    let folder_id = graph_folder_id(account(), "inbox");
    let value = json!({
        "value": [{
            "id": "M1",
            "subject": "Hi",
            "from": {"emailAddress": {"name": "Alice", "address": "alice@x.com"}},
            "bodyPreview": "hello",
            "isRead": true,
            "flag": {"flagStatus": "flagged"},
            "hasAttachments": true
        }]
    });
    let envelopes = parse_messages(account(), folder_id, &value).unwrap();
    assert_eq!(envelopes.len(), 1);
    let m = &envelopes[0];
    assert_eq!(m.subject, "Hi");
    assert_eq!(m.from.address, "alice@x.com");
    assert!(m.seen);
    assert!(m.flagged);
    assert!(m.has_attachment);
}

#[test]
fn builds_graph_send_message() {
    let draft = crate::OutboundMessage {
        from: EmailAddress {
            display_name: None,
            address: "me@x.com".to_owned(),
        },
        to: vec![EmailAddress {
            display_name: Some("Bob".to_owned()),
            address: "bob@y.com".to_owned(),
        }],
        cc: vec![],
        bcc: vec![],
        subject: "Hi".to_owned(),
        text_body: "plain".to_owned(),
        html_body: Some("<p>rich</p>".to_owned()),
        attachments: vec![],
        request_read_receipt: false,
        extra_headers: vec![],
    };
    let message = outbound_to_graph_message(&draft);
    assert_eq!(message["subject"], json!("Hi"));
    assert_eq!(message["body"]["contentType"], json!("HTML"));
    assert_eq!(message["body"]["content"], json!("<p>rich</p>"));
    assert_eq!(
        message["toRecipients"][0]["emailAddress"]["address"],
        json!("bob@y.com")
    );
}

#[test]
fn builds_flag_patch() {
    assert_eq!(build_flag_patch(Some(true), None), json!({"isRead": true}));
    assert_eq!(
        build_flag_patch(None, Some(true)),
        json!({"flag": {"flagStatus": "flagged"}})
    );
    assert_eq!(
        build_flag_patch(None, Some(false)),
        json!({"flag": {"flagStatus": "notFlagged"}})
    );
}
