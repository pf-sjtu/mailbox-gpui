use super::*;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};

const TARGET: &str = "<Case.Sensitive@example.test>";
const SEARCH: &str = "UID SEARCH HEADER Message-ID \"<Case.Sensitive@example.test>\"";
const SELECTED: &str = "* 3 EXISTS\r\n* OK [UIDVALIDITY 7] current\r\n";

type Step = (&'static str, String, &'static str);

#[tokio::test]
async fn archive_copy_requires_same_uid_envelope_and_authoritative_identity() {
    for (uid, mid, completion, valid) in [
        (7, "NIL", "OK", true),
        (7, "\"<Case.Sensitive@example.test>\"", "OK", true),
        (7, "\"<different@example.test>\"", "OK", false),
        (9, "NIL", "OK", false),
        (7, "NIL", "NO", false),
    ] {
        let steps = vec![
            ("EXAMINE \"INBOX\"", SELECTED.to_owned(), "OK"),
            (SEARCH, "* SEARCH 7\r\n".to_owned(), "OK"),
            (
                "UID FETCH 7 (UID BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])",
                header(7, &format!("Message-ID: {TARGET}\r\n\r\n")),
                "OK",
            ),
            (
                "UID FETCH 7 (UID FLAGS INTERNALDATE ENVELOPE RFC822.SIZE)",
                format!(
                    "* 1 FETCH (UID {uid} FLAGS () ENVELOPE (NIL \"fixture\" NIL NIL NIL NIL NIL NIL NIL {mid}) RFC822.SIZE 123)\r\n"
                ),
                completion,
            ),
        ];
        let (mut session, server) = script(steps).await;
        let result = archive::find_on_session(&mut session, "INBOX", 7, TARGET).await;
        server.await.unwrap();
        if valid {
            let ImapArchiveCopyLookup::Unique(envelope) = result.unwrap() else {
                panic!("expected verified envelope")
            };
            assert_eq!(envelope.uid, 7);
            assert_eq!(envelope.rfc_message_id.as_deref(), Some(TARGET));
            assert_eq!(envelope.wire_size, Some(123));
            assert!(!envelope.seen);
        } else {
            assert!(result.is_err(), "unsafe envelope accepted: {result:?}");
        }
    }
}

async fn script(
    steps: Vec<Step>,
) -> (
    async_imap::Session<Ingress<DuplexStream>>,
    tokio::task::JoinHandle<()>,
) {
    let (client, server) = tokio::io::duplex(4096);
    let server = tokio::spawn(async move {
        let mut wire = BufReader::new(server);
        let mut line = String::new();
        wire.read_line(&mut line).await.unwrap();
        let (tag, command) = line.split_once(' ').unwrap();
        assert!(command.starts_with("LOGIN "));
        wire.get_mut()
            .write_all(format!("{tag} OK auth\r\n").as_bytes())
            .await
            .unwrap();
        for (expected, response, completion) in steps {
            line.clear();
            wire.read_line(&mut line).await.unwrap();
            let (tag, command) = line.trim_end().split_once(' ').unwrap();
            assert_eq!(command, expected);
            wire.get_mut().write_all(response.as_bytes()).await.unwrap();
            wire.get_mut()
                .write_all(format!("{tag} {completion} completed\r\n").as_bytes())
                .await
                .unwrap();
        }
    });
    let session = async_imap::Client::new(Ingress::new(client, 16_384))
        .login("fixture", "fixture")
        .await
        .unwrap();
    (session, server)
}

fn header(uid: u32, value: &str) -> String {
    format!(
        "* 1 FETCH (UID {uid} BODY[HEADER.FIELDS (MESSAGE-ID)] {{{}}}\r\n{value})\r\n",
        value.len()
    )
}

async fn lookup(steps: Vec<Step>) -> AppResult<ImapMessageIdLookup> {
    let (mut session, server) = script(steps).await;
    let found = find_on_session(&mut session, "INBOX", 7, TARGET).await;
    server.await.unwrap();
    found
}

#[test]
fn strict_message_id_preserves_case_and_rejects_duplicate_or_injected_headers() {
    assert_eq!(
        normalize_imap_message_id("  Case.Sensitive@example.test\t").as_deref(),
        Some(TARGET)
    );
    for invalid in [
        "<a@example.test> <b@example.test>",
        "<a@x>\r\nUID STORE",
        "<a..b@x>",
        "<a@.x>",
        "<a@x> unparsed",
        "a@example.test\0",
    ] {
        assert!(
            normalize_imap_message_id(invalid).is_none(),
            "accepted {invalid:?}"
        );
    }
    assert_eq!(single_imap_message_id_header(b"Subject: fixture\r\nMessage-ID:\r\n \t<Case.Sensitive@example.test>\r\nX-Other: ok\r\n\r\nbody").as_deref(), Some(TARGET));
    assert!(
        single_imap_message_id_header(b"Message-ID: <a@x>\r\nmessage-id: <a@x>\r\n\r\n").is_none()
    );
    assert!(single_imap_message_id_header(b"Message-ID: <a@x>\r\n").is_none());
    assert!(single_imap_message_id_header(b"Subject: \r\n Message-ID: <a@x>\r\n\r\n").is_none());
}

#[tokio::test]
async fn broad_candidates_use_case_sensitive_full_values_and_detect_ambiguity() {
    let exact = header(7, "Message-ID: <Case.Sensitive@example.test>\r\n\r\n");
    let same = header(9, "message-id: <Case.Sensitive@example.test>\r\n\r\n");
    let case_differs = header(9, "Message-ID: <case.Sensitive@example.test>\r\n\r\n");
    let substring = header(7, "Message-ID: <x.Case.Sensitive@example.test>\r\n\r\n");
    let duplicate = header(
        9,
        "Message-ID: <Case.Sensitive@example.test>\r\nMessage-ID: <other@example.test>\r\n\r\n",
    );
    for (headers, expected) in [
        (
            format!("{exact}{case_differs}"),
            ImapMessageIdLookup::Unique(7),
        ),
        (
            format!("{substring}{case_differs}"),
            ImapMessageIdLookup::Missing,
        ),
        (format!("{exact}{same}"), ImapMessageIdLookup::Ambiguous),
        (
            format!("{exact}{duplicate}"),
            ImapMessageIdLookup::Ambiguous,
        ),
    ] {
        assert_eq!(
            lookup(vec![
                ("EXAMINE \"INBOX\"", SELECTED.to_owned(), "OK [READ-ONLY]"),
                (SEARCH, "* SEARCH 7 9\r\n".to_owned(), "OK"),
                (
                    "UID FETCH 7,9 (UID BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])",
                    headers,
                    "OK"
                ),
            ])
            .await
            .unwrap(),
            expected
        );
    }
}

#[tokio::test]
async fn lookup_fails_closed_for_partial_search_headers_and_tags() {
    for (response, completion) in [
        ("", "OK"),
        ("* SEARCH 7\r\n", "NO"),
        ("* SEARCH 7\r\n* SEARCH 9\r\n", "OK"),
        ("* SEARCH 0\r\n", "OK"),
    ] {
        assert!(
            lookup(vec![
                ("EXAMINE \"INBOX\"", SELECTED.to_owned(), "OK [READ-ONLY]"),
                (SEARCH, response.to_owned(), completion)
            ])
            .await
            .is_err()
        );
    }
    let exact = header(7, "Message-ID: <Case.Sensitive@example.test>\r\n\r\n");
    for (searched, response, completion) in [
        ("* SEARCH 7 9\r\n", exact.clone(), "OK"),
        (
            "* SEARCH 7 9\r\n",
            format!("{exact}{}", header(9, "\r\n")),
            "BAD",
        ),
        (
            "* SEARCH 7 9\r\n",
            format!("{exact}{}", header(9, "\r\n")),
            "OK [UIDVALIDITY 8]",
        ),
        (
            "* SEARCH 7 9\r\n",
            format!(
                "{}{exact}",
                header(9, "\r\n").replace("HEADER.FIELDS (MESSAGE-ID)", "HEADER")
            ),
            "OK",
        ),
    ] {
        assert!(
            lookup(vec![
                ("EXAMINE \"INBOX\"", SELECTED.to_owned(), "OK [READ-ONLY]"),
                (SEARCH, searched.to_owned(), "OK"),
                (
                    "UID FETCH 7,9 (UID BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])",
                    response,
                    completion
                ),
            ])
            .await
            .is_err()
        );
    }
    assert!(
        lookup(vec![(
            "EXAMINE \"INBOX\"",
            "* OK [UIDVALIDITY 8] new generation\r\n".to_owned(),
            "OK [READ-ONLY]"
        )])
        .await
        .is_err()
    );
}

#[tokio::test]
async fn empty_search_is_missing_and_excess_candidates_are_ambiguous() {
    let excess = format!(
        "* SEARCH {}\r\n",
        (1..=33)
            .map(|uid| uid.to_string())
            .collect::<Vec<_>>()
            .join(" ")
    );
    for (search_body, expected) in [
        ("* SEARCH\r\n".to_owned(), ImapMessageIdLookup::Missing),
        (excess, ImapMessageIdLookup::Ambiguous),
    ] {
        assert_eq!(
            lookup(vec![
                ("EXAMINE \"INBOX\"", SELECTED.to_owned(), "OK [READ-ONLY]"),
                (SEARCH, search_body, "OK")
            ])
            .await
            .unwrap(),
            expected
        );
    }
}

#[tokio::test]
async fn contradictory_examine_is_rejected_before_search() {
    let error = lookup(vec![(
        "EXAMINE \"INBOX\"",
        format!("* OK [UIDVALIDITY 8] contradiction\r\n{SELECTED}"),
        "OK [READ-ONLY]",
    )])
    .await
    .unwrap_err();
    assert!(matches!(
        error,
        AppError::Network { code, .. } if code == "IMAP_UIDVALIDITY_CHANGED_REQUIRES_RESYNC"
    ));
}

#[tokio::test]
async fn oversized_header_declaration_is_rejected_without_reading_its_payload() {
    let error = lookup(vec![
        ("EXAMINE \"INBOX\"", SELECTED.to_owned(), "OK [READ-ONLY]"),
        (SEARCH, "* SEARCH 7\r\n".to_owned(), "OK"),
        (
            "UID FETCH 7 (UID BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])",
            format!(
                "* 1 FETCH (UID 7 BODY[HEADER.FIELDS (MESSAGE-ID)] {{{}}}\r\n",
                HEADER_LIMIT + 1
            ),
            "OK",
        ),
    ])
    .await
    .unwrap_err();
    assert!(matches!(
        error,
        AppError::Network { code, .. } if code == "IMAP_MESSAGE_ID_LOOKUP_LIMIT"
    ));
}

#[tokio::test]
async fn complete_selected_literal_can_end_after_the_last_header_line() {
    for (literal, expected) in [
        (
            "Message-ID: <Case.Sensitive@example.test>\r\n",
            ImapMessageIdLookup::Unique(7),
        ),
        (
            "Message-ID: <Case.Sensitive@example.test>",
            ImapMessageIdLookup::Ambiguous,
        ),
        (
            "Message-ID: <Case.Sensitive@example.test>\n",
            ImapMessageIdLookup::Ambiguous,
        ),
        (
            "Message-ID: <Case.Sensitive@example.test>\r\nMessage-ID: <duplicate@x>\r\n",
            ImapMessageIdLookup::Ambiguous,
        ),
    ] {
        assert_eq!(
            lookup(vec![
                ("EXAMINE \"INBOX\"", SELECTED.to_owned(), "OK [READ-ONLY]"),
                (SEARCH, "* SEARCH 7\r\n".to_owned(), "OK"),
                (
                    "UID FETCH 7 (UID BODY.PEEK[HEADER.FIELDS (MESSAGE-ID)])",
                    header(7, literal),
                    "OK",
                ),
            ])
            .await
            .unwrap(),
            expected,
        );
    }
}
