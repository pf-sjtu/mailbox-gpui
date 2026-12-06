use super::*;
use async_imap::imap_proto::{
    BodyContentCommon, BodyContentSinglePart, ContentEncoding, ContentType,
};

#[test]
fn synthesized_body_parses_text_and_html() {
    let header = "From: Alice <a@example.com>\r\nSubject: hi\r\n\
        Content-Type: multipart/mixed;\r\n\tboundary=\"orig\"\r\n\
        Content-Transfer-Encoding: 7bit\r\nDate: Tue, 1 Apr 2025 10:00:00 +0000\r\n\r\n";
    let parts = vec![
        (
            b"Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 7bit\r\n"
                .to_vec(),
            b"hello plain".to_vec(),
        ),
        (
            b"Content-Type: text/html; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n"
                .to_vec(),
            b"PGI+aGkgaHRtbDwvYj4=".to_vec(),
        ),
    ];
    let raw = synthesize_text_rfc822(header.as_bytes(), &parts);
    let message = mail_parser::MessageParser::default()
        .parse(&raw)
        .expect("synthesized message parses");
    assert_eq!(message.body_text(0).as_deref(), Some("hello plain"));
    assert_eq!(message.body_html(0).as_deref(), Some("<b>hi html</b>"));
    assert_eq!(message.subject(), Some("hi"));
    // 原 mixed 头已被替换：无附件被误识别。
    assert_eq!(message.attachments().count(), 0);
}

#[test]
fn synthesize_strips_content_headers_with_continuation() {
    let header = "Subject: s\nContent-Type: text/plain;\n charset=utf-8\nX-Keep: yes\n\n";
    let raw = synthesize_text_rfc822(
        header.as_bytes(),
        &[(b"Content-Type: text/plain\r\n".to_vec(), b"body".to_vec())],
    );
    let text = String::from_utf8(raw).expect("utf8");
    assert!(text.contains("X-Keep: yes"));
    assert!(!text.contains("charset=utf-8\n"));
    assert!(text.contains("multipart/alternative"));
}

#[test]
fn synthesis_preserves_non_utf8_header_and_body_octets() {
    let header = b"Subject: original\r\nX-Original: caf\xe9\r\nContent-Type: multipart/mixed;\r\n old-boundary=yes\r\n\r\n";
    let mime = b"Content-Type: text/plain; charset=iso-8859-1\r\nX-Part: caf\xe9\r\n\r\n";
    let body = b"caf\xe9\r\n";
    let raw = synthesize_text_rfc822(header, &[(mime.to_vec(), body.to_vec())]);
    let contains = |octets: &[u8]| raw.windows(octets.len()).any(|window| window == octets);
    assert!(contains(b"X-Original: caf\xe9\r\n"));
    assert!(contains(b"X-Part: caf\xe9\r\n\r\ncaf\xe9\r\n\r\n--"));
    assert!(!contains(b"old-boundary=yes"));
    let message = mail_parser::MessageParser::default().parse(&raw).unwrap();
    assert_eq!(message.body_text(0).as_deref(), Some("caf\u{e9}\r\n"));
}

#[test]
fn fallback_does_not_copy_unsafe_charset_into_headers() {
    let content_type = ContentType {
        ty: "text".into(),
        subtype: "html".into(),
        params: Some(vec![("charset".into(), "utf-8\r\nX-Injected: yes".into())]),
    };
    assert!(fallback_text_mime("html", &content_type, &ContentEncoding::EightBit).is_none());
}

#[test]
fn collect_leaves_finds_nested_text_parts() {
    // multipart/mixed[ text/plain, multipart/alternative[text/plain, text/html], image ]
    fn leaf(subtype: &'static str) -> BodyStructure<'static> {
        BodyStructure::Text {
            common: BodyContentCommon {
                ty: ContentType {
                    ty: "text".into(),
                    subtype: subtype.into(),
                    params: None,
                },
                disposition: None,
                language: None,
                location: None,
            },
            other: BodyContentSinglePart {
                id: None,
                md5: None,
                description: None,
                transfer_encoding: ContentEncoding::SevenBit,
                octets: 10,
            },
            lines: 1,
            extension: None,
        }
    }
    let image = BodyStructure::Basic {
        common: BodyContentCommon {
            ty: ContentType {
                ty: "image".into(),
                subtype: "png".into(),
                params: None,
            },
            disposition: None,
            language: None,
            location: None,
        },
        other: BodyContentSinglePart {
            id: None,
            md5: None,
            description: None,
            transfer_encoding: ContentEncoding::Base64,
            octets: 999_999,
        },
        extension: None,
    };
    let alternative = BodyStructure::Multipart {
        common: BodyContentCommon {
            ty: ContentType {
                ty: "multipart".into(),
                subtype: "alternative".into(),
                params: None,
            },
            disposition: None,
            language: None,
            location: None,
        },
        bodies: vec![leaf("plain"), leaf("html")],
        extension: None,
    };
    let mixed = BodyStructure::Multipart {
        common: BodyContentCommon {
            ty: ContentType {
                ty: "multipart".into(),
                subtype: "mixed".into(),
                params: None,
            },
            disposition: None,
            language: None,
            location: None,
        },
        bodies: vec![leaf("plain"), alternative, image],
        extension: None,
    };
    let mut prefix = Vec::new();
    let mut leaves = Vec::new();
    collect_text_leaves(&mixed, &mut prefix, &mut leaves);
    let paths: Vec<_> = leaves.into_iter().map(|leaf| leaf.path).collect();
    assert_eq!(paths, vec![vec![1], vec![2, 1], vec![2, 2]]);
}

const UID: u32 = 42;

#[tokio::test]
async fn size_probe_uses_the_authenticated_examine_session_for_all_plans() {
    const HEADER: &[u8] = b"Subject: same session\r\nContent-Type: text/plain\r\n\r\n";
    const RAW: &[u8] = b"Subject: same session\r\nContent-Type: text/plain\r\n\r\ntext";
    for size in [
        None,
        Some(1024_u64),
        Some(4_294_967_296),
        Some(9_223_372_036_854_775_807),
    ] {
        let size_item = size.map_or_else(String::new, |value| format!(" RFC822.SIZE {value}"));
        let mut metadata = format!("* 1 FETCH (UID 9 RFC822.SIZE 99)\r\n* 1 FETCH (UID 42 BODYSTRUCTURE (\"TEXT\" \"PLAIN\" NIL NIL NIL \"7BIT\" 4 1){size_item})\r\n").into_bytes();
        let full = size == Some(1024);
        let mut steps = vec![
            (
                "EXAMINE \"INBOX\"",
                b"* 1 EXISTS\r\n* OK [UIDVALIDITY 7] stable\r\n".to_vec(),
                "OK [READ-ONLY] examined",
            ),
            (
                "UID FETCH 42 (UID BODYSTRUCTURE RFC822.SIZE)",
                std::mem::take(&mut metadata),
                "OK metadata",
            ),
        ];
        if full {
            steps.push((
                "UID FETCH 42 BODY.PEEK[]",
                fetch_response(UID, &[("]", RAW)]),
                "OK full",
            ));
        } else {
            steps.push((
                "UID FETCH 42 (BODY.PEEK[HEADER] BODY.PEEK[1]<0.2097152>)",
                fetch_response(UID, &[("HEADER]", HEADER), ("1]<0>", b"text")]),
                "OK partial",
            ));
        }
        let (mut session, wire) = script(steps).await;
        crate::imap::misc_ops::examine_body_mailbox(&mut session, "INBOX", Some(7))
            .await
            .unwrap();
        let result = TextFetchSession {
            session: &mut session,
            snapshot: Some(ReconcileSnapshot {
                uid_validity: 7,
                highest_modseq: None,
            }),
        }
        .fetch_one(UID)
        .await
        .unwrap();
        assert_eq!(result.wire_size, size);
        assert_eq!(result.partial, !full);
        assert_eq!(result.raw.as_deref(), Some(RAW));
        assert!(!result.has_attachment);
        assert!(result.error.is_none());
        wire.await.unwrap();
    }
}

type WireStep = (&'static str, Vec<u8>, &'static str);

fn fetch_response(uid: u32, sections: &[(&str, &[u8])]) -> Vec<u8> {
    let mut wire = format!("* 1 FETCH (UID {uid}").into_bytes();
    for &(section, payload) in sections {
        write!(wire, " BODY[{section} {{{}}}\r\n", payload.len()).unwrap();
        wire.extend_from_slice(payload);
    }
    wire.extend_from_slice(b")\r\n");
    wire
}

async fn script(
    steps: Vec<WireStep>,
) -> (
    async_imap::Session<tokio::io::DuplexStream>,
    tokio::task::JoinHandle<()>,
) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (client, server) = tokio::io::duplex(4096);
    let task = tokio::spawn(async move {
        let mut server = BufReader::new(server);
        let mut line = String::new();
        server.read_line(&mut line).await.unwrap();
        let (tag, _) = line.split_once(' ').unwrap();
        server
            .get_mut()
            .write_all(format!("{tag} OK login\r\n").as_bytes())
            .await
            .unwrap();
        for (expected, response, status) in steps {
            line.clear();
            server.read_line(&mut line).await.unwrap();
            let (tag, command) = line.trim_end().split_once(' ').unwrap();
            assert_eq!(command, expected);
            server.get_mut().write_all(&response).await.unwrap();
            server
                .get_mut()
                .write_all(format!("{tag} {status}\r\n").as_bytes())
                .await
                .unwrap();
        }
    });
    let session = async_imap::Client::new(client)
        .login("fixture", "fixture")
        .await
        .unwrap();
    (session, task)
}

#[tokio::test]
async fn combined_fetch_recovers_only_missing_sections_in_leaf_order() {
    let header = b"Subject: section test\r\nContent-Type: multipart/mixed\r\n\r\n";
    let mime = b"Content-Type: text/plain; charset=iso-8859-1\r\nX-Original: caf\xe9\r\n\r\n";
    let metadata = b"* 1 FETCH (UID 42 BODYSTRUCTURE (\
        (\"TEXT\" \"PLAIN\" NIL NIL NIL \"8BIT\" 10 1)\
        ((\"TEXT\" \"PLAIN\" NIL NIL NIL \"8BIT\" 11 1)\
        (\"IMAGE\" \"PNG\" NIL NIL NIL \"BASE64\" 1000) \"MIXED\")\
        (\"TEXT\" \"PLAIN\" NIL NIL NIL \"8BIT\" 10 1) \"MIXED\"))\r\n\
        * 1 FETCH (UID 42 RFC822.SIZE 1024)\r\n";
    let mut combined = fetch_response(9, &[("2.1]", b"unexpected UID")]);
    combined.extend_from_slice(&fetch_response(
        UID,
        &[
            ("HEADER]", header),
            ("1.MIME]", mime),
            ("1]", b"first caf\xe9"),
            ("2.1.MIME]", mime),
        ],
    ));
    let (mut session, wire) = script(vec![
        (
            "UID FETCH 42 (UID BODYSTRUCTURE RFC822.SIZE)",
            metadata.to_vec(),
            "OK metadata",
        ),
        (
            "UID FETCH 42 (BODY.PEEK[HEADER] BODY.PEEK[1.MIME] BODY.PEEK[1] BODY.PEEK[2.1.MIME] BODY.PEEK[2.1] BODY.PEEK[3.MIME] BODY.PEEK[3])",
            combined,
            "OK combined",
        ),
        (
            "UID FETCH 42 BODY.PEEK[2.1]",
            fetch_response(UID, &[("2.1]", b"second caf\xe9")]),
            "OK missing body",
        ),
        (
            "UID FETCH 42 (BODY.PEEK[3.MIME] BODY.PEEK[3])",
            fetch_response(UID, &[("3]", b"third caf\xe9")]),
            "OK missing leaf",
        ),
        (
            "UID FETCH 42 BODY.PEEK[3.MIME]",
            fetch_response(UID, &[("3.MIME]", mime)]),
            "OK missing MIME header",
        ),
    ]).await;
    let mut client = TextFetchSession {
        session: &mut session,
        snapshot: None,
    };
    let result = client.fetch_one(UID).await.unwrap();
    assert!(result.partial && result.has_attachment);
    let raw = result.raw.expect("multipart body available");
    assert!(raw.windows(mime.len()).any(|window| window == mime));
    let offsets = [
        b"first caf\xe9".as_slice(),
        b"second caf\xe9",
        b"third caf\xe9",
    ]
    .map(|body| {
        let mut matches = raw
            .windows(body.len())
            .enumerate()
            .filter(|(_, bytes)| *bytes == body);
        let (position, _) = matches.next().expect("raw body octets present");
        assert!(matches.next().is_none(), "body was not duplicated");
        position
    });
    assert!(offsets.windows(2).all(|window| window[0] < window[1]));
    wire.await.unwrap();
}

#[tokio::test]
async fn nested_html_recovers_when_server_returns_enclosing_mime_header() {
    let metadata = b"* 1 FETCH (UID 42 RFC822.SIZE 1200 BODYSTRUCTURE (\
        (\"APPLICATION\" \"PDF\" NIL NIL NIL \"BASE64\" 1000)\
        ((\"TEXT\" \"HTML\" (\"CHARSET\" \"ISO-8859-1\") NIL NIL \"QUOTED-PRINTABLE\" 56 1)\
        (\"IMAGE\" \"PNG\" NIL NIL NIL \"BASE64\" 100) \"RELATED\") \"MIXED\"))\r\n";
    let encoded = b"<b>caf=E9</b><img src=3D\"cid:logo\">";
    let (mut session, wire) = script(vec![
        (
            "UID FETCH 42 (UID BODYSTRUCTURE RFC822.SIZE)",
            metadata.to_vec(),
            "OK metadata",
        ),
        (
            "UID FETCH 42 (BODY.PEEK[HEADER] BODY.PEEK[2.1.MIME] BODY.PEEK[2.1])",
            fetch_response(
                UID,
                &[
                    (
                        "HEADER]",
                        b"Subject: nested HTML\r\nContent-Type: multipart/mixed\r\n\r\n",
                    ),
                    (
                        "2.1.MIME]",
                        b"Content-Type: multipart/related; boundary=wrong-layer\r\n\r\n",
                    ),
                    ("2.1]", encoded),
                ],
            ),
            "OK body",
        ),
    ])
    .await;
    let mut client = TextFetchSession {
        session: &mut session,
        snapshot: None,
    };
    let raw = client.fetch_one(UID).await.unwrap().raw.unwrap();
    let message = mail_parser::MessageParser::default().parse(&raw).unwrap();
    assert_eq!(
        message.body_html(0).as_deref(),
        Some("<b>caf\u{e9}</b><img src=\"cid:logo\">")
    );
    assert!(raw.windows(encoded.len()).any(|window| window == encoded));
    wire.await.unwrap();
}

#[tokio::test]
async fn truncated_fetch_requires_offset_zero_and_has_one_header_separator() {
    let header = b"Subject: test\r\nContent-Type: text/plain; charset=iso-8859-1\r\n\r\n";
    let (mut session, wire) = script(vec![
        (
            "UID FETCH 42 (BODY.PEEK[HEADER] BODY.PEEK[1]<0.2097152>)",
            fetch_response(UID, &[("HEADER]", header), ("1]<4>", b"wrong offset")]),
            "OK partial",
        ),
        (
            "UID FETCH 42 BODY.PEEK[1]<0.2097152>",
            fetch_response(UID, &[("1]<0>", b"tell me caf\xe9\r\n")]),
            "OK correct offset",
        ),
    ])
    .await;
    let mut client = TextFetchSession {
        session: &mut session,
        snapshot: None,
    };
    assert_eq!(
        client.truncated_single(UID).await.unwrap(),
        [header.as_slice(), b"tell me caf\xe9\r\n"].concat()
    );
    wire.await.unwrap();
}

#[tokio::test]
async fn wide_rfc822_size_preserves_only_the_proven_full_body_fallback() {
    const RAW: &[u8] = b"Subject: small compatibility fallback\r\n\r\ntext";
    for (size, full) in [
        ("", false),
        (" RFC822.SIZE 4294967296", false),
        (" RFC822.SIZE 9223372036854775807", false),
        (" RFC822.SIZE 1500000", true),
        (" RFC822.SIZE 536870911", true),
        (" RFC822.SIZE 536870912", false),
    ] {
        let metadata = format!(
            "* 1 FETCH (UID 42 BODYSTRUCTURE ((\"TEXT\" \"PLAIN\" NIL NIL NIL \"7BIT\" 10 1) \"ALTERNATIVE\"){size})\r\n"
        ).into_bytes();
        let mut steps = vec![
            (
                "UID FETCH 42 (UID BODYSTRUCTURE RFC822.SIZE)",
                metadata,
                "OK metadata",
            ),
            (
                "UID FETCH 42 (BODY.PEEK[HEADER] BODY.PEEK[1.MIME] BODY.PEEK[1])",
                Vec::new(),
                "NO multipart sections",
            ),
            ("UID FETCH 42 BODY.PEEK[HEADER]", Vec::new(), "NO header"),
        ];
        if full {
            steps.push((
                "UID FETCH 42 BODY.PEEK[]",
                fetch_response(UID, &[("]", RAW)]),
                "OK full compatibility",
            ));
        }
        let (mut session, wire) = script(steps).await;
        let mut client = TextFetchSession {
            session: &mut session,
            snapshot: None,
        };
        let result = client.fetch_one(UID).await.unwrap();
        let expected_size = size
            .strip_prefix(" RFC822.SIZE ")
            .map(|value| value.parse::<u64>().unwrap());
        assert_eq!(result.wire_size, expected_size);
        assert_eq!(result.partial, !full);
        if full {
            assert_eq!(result.raw.as_deref(), Some(RAW));
            assert!(result.error.is_none());
        } else {
            assert!(result.raw.is_none());
            assert!(
                result
                    .error
                    .as_deref()
                    .is_some_and(|error| error.contains("IMAP_TEXT_PARTS_EMPTY"))
            );
        }
        wire.await.unwrap();
    }
}

#[tokio::test]
async fn checked_fetch_discards_body_on_late_epoch_change() {
    let (mut session, wire) = script(vec![(
        "UID FETCH 42 BODY.PEEK[]",
        fetch_response(UID, &[("]", b"Subject: reused uid\r\n\r\nwrong message")]),
        "OK [UIDVALIDITY 19] epoch changed",
    )])
    .await;
    let mut client = TextFetchSession {
        session: &mut session,
        snapshot: Some(ReconcileSnapshot {
            uid_validity: 18,
            highest_modseq: None,
        }),
    };
    let result = client.full_body(UID).await;
    assert!(
        matches!(result, Err(error) if has_error_code(&error, "IMAP_UIDVALIDITY_CHANGED_REQUIRES_RESYNC"))
    );
    wire.await.unwrap();
}
