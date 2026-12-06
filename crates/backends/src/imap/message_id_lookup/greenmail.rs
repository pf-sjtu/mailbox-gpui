use super::*;

const USER: &str = "archive-locator@example.test";
const MAILBOX: &str = "LocatorSandbox";
const TARGET: &str = "<Case.Sensitive@example.test>";
const AUTH: ImapAuthKind = ImapAuthKind::Password;

#[tokio::test]
#[ignore = "需要独立回环 GreenMail IMAPS 沙箱"]
async fn greenmail_archive_message_id_locator() {
    let port = std::env::var("MAILBOX_LOCATOR_SANDBOX_PORT")
        .expect("启动独立的 GreenMail 测试实例")
        .parse::<u16>()
        .unwrap();
    let password = std::env::var("MAILBOX_LOCATOR_SANDBOX_PASSWORD").unwrap();
    let client = AsyncImapClient::new(ImapConnectionConfig {
        account_id: Uuid::new_v4(),
        host: "127.0.0.1".to_owned(),
        port,
        security: SocketSecurity::Ssl,
        timeout: Duration::from_secs(10),
    });
    let mut fixture = client.login(USER, &password, AUTH).await.unwrap();
    fixture.create(MAILBOX).await.unwrap();
    for (subject, message_id) in [
        ("standalone-target", TARGET),
        ("case-variant", "<case.sensitive@example.test>"),
        (
            "substring-variant",
            "<outer@[prefix:<Case.Sensitive@example.test>:suffix]>",
        ),
    ] {
        append_fixture(&mut fixture, subject, message_id).await;
    }
    let selected = fixture.examine(MAILBOX).await.unwrap();
    let validity = u64::from(selected.uid_validity.unwrap());
    let expected = fixture
        .uid_search("HEADER Subject \"standalone-target\"")
        .await
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    let candidates = fixture
        .uid_search(format!("HEADER Message-ID {}", quote_mailbox(TARGET)))
        .await
        .unwrap();
    assert!(candidates.contains(&expected));
    assert_eq!(candidates.len(), 3, "大小写及子串候选均应进入核验");
    eprintln!("greenmail_locator candidate_count={}", candidates.len());
    verify_actual_header_literal(&mut fixture, expected).await;

    let check_seen = || async {
        client
            .fetch_verified_uid_flags(USER, &password, MAILBOX, expected, validity, AUTH)
            .await
            .unwrap()
            .unwrap()
            .seen
    };
    assert!(!check_seen().await);
    let lookup = |expected_validity, message_id| {
        client.find_uid_by_message_id_checked(
            USER,
            &password,
            MAILBOX,
            AUTH,
            expected_validity,
            message_id,
        )
    };
    assert_eq!(
        lookup(validity, TARGET).await.unwrap(),
        ImapMessageIdLookup::Unique(expected)
    );
    let copy = client
        .find_archive_copy_checked(USER, &password, MAILBOX, AUTH, validity, TARGET)
        .await
        .unwrap();
    let ImapArchiveCopyLookup::Unique(envelope) = copy else {
        panic!("expected unique archive envelope")
    };
    assert_eq!(envelope.uid, expected);
    assert_eq!(envelope.rfc_message_id.as_deref(), Some(TARGET));
    assert_eq!(envelope.subject.as_deref(), Some("standalone-target"));
    assert!(!envelope.seen);
    let raw = client
        .fetch_message_body_checked(USER, &password, MAILBOX, expected, AUTH, validity)
        .await
        .unwrap();
    assert_eq!(single_imap_message_id_header(&raw).as_deref(), Some(TARGET));
    assert!(raw.ends_with(b"Fixture body\r\n"));
    assert!(!check_seen().await);
    eprintln!("greenmail_locator archive_envelope=verified body_peek=verified seen=false");
    assert_eq!(
        lookup(validity, "<absent@example.test>").await.unwrap(),
        ImapMessageIdLookup::Missing
    );
    assert!(matches!(
        lookup(validity + 1, TARGET).await,
        Err(AppError::Network { code, .. }) if code == "IMAP_UIDVALIDITY_CHANGED_REQUIRES_RESYNC"
    ));
    append_fixture(&mut fixture, "second-exact", TARGET).await;
    assert_eq!(
        lookup(validity, TARGET).await.unwrap(),
        ImapMessageIdLookup::Ambiguous
    );
    assert!(!check_seen().await);
    eprintln!(
        "greenmail_locator unique=confirmed missing=confirmed duplicate=ambiguous stale=blocked seen=false"
    );
    fixture.logout().await.unwrap();
}

async fn verify_actual_header_literal(session: &mut ImapSession, uid: u32) {
    let mut observed_selector = false;
    let mut observed_literal = false;
    assert!(
        run_checked(
            session,
            &format!("UID FETCH {uid} (UID BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])"),
            None,
            |response, raw| {
                if let Response::Fetch(_, attributes) = response {
                    for attr in attributes {
                        if let AttributeValue::BodySection {
                            data: Some(data), ..
                        } = attr
                        {
                            observed_selector |= has_exact_wire_selector(raw, data);
                            observed_literal |= matches!(
                                parse_message_id_headers(data, true),
                                HeaderIdentity::Single(id) if id == TARGET
                            );
                        }
                    }
                }
            },
        )
        .await
        .unwrap()
    );
    eprintln!(
        "greenmail_locator exact_wire_selector={observed_selector} verified_header_literal={observed_literal}"
    );
    assert!(observed_selector && observed_literal);
}

async fn append_fixture(session: &mut ImapSession, subject: &str, message_id: &str) {
    session
        .append(
            MAILBOX,
            None,
            None,
            format!(
                "From: <sender@example.test>\r\nTo: <{USER}>\r\nSubject: {subject}\r\nMessage-ID: {message_id}\r\n\r\nFixture body\r\n"
            ),
        )
        .await
        .unwrap();
}
