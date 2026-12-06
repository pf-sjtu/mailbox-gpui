use super::*;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

async fn fixture(
    data: &'static str,
    completion: &'static str,
) -> (
    async_imap::Session<Ingress<tokio::io::DuplexStream>>,
    tokio::task::JoinHandle<()>,
) {
    let (client, server) = tokio::io::duplex(1024);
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
        line.clear();
        server.read_line(&mut line).await.unwrap();
        let (tag, command) = line.trim_end().split_once(' ').unwrap();
        assert_eq!(command, "UID FETCH 7 (UID BODY.PEEK[2.1]<0.5>)");
        server.get_mut().write_all(data.as_bytes()).await.unwrap();
        server
            .get_mut()
            .write_all(format!("{tag} {completion} completed\r\n").as_bytes())
            .await
            .unwrap();
    });
    let session = async_imap::Client::new(Ingress::new(client, 1024))
        .login("fixture", "fixture")
        .await
        .unwrap();
    (session, task)
}

#[tokio::test]
async fn only_matching_offset_and_tag_can_produce_attachment_bytes() {
    let snapshot = ReconcileSnapshot {
        uid_validity: 7,
        highest_modseq: None,
    };
    for (data, completion, should_succeed) in [
        ("* 1 FETCH (UID 7 BODY[2.1]<0> {4}\r\nYWJj)\r\n", "OK", true),
        ("* 1 FETCH (UID 7 BODY[2.1]<0>{4}\r\nYWJj)\r\n", "OK", true),
        (
            "* 1 FETCH (UID 7 BODY[2.1]<0> {4}\r\nYWJj)\r\n",
            "NO",
            false,
        ),
        (
            "* 1 FETCH (UID 9 BODY[2.1]<0> {4}\r\nYWJj)\r\n",
            "OK",
            false,
        ),
        (
            "* 1 FETCH (UID 7 BODY[2.2]<0> {4}\r\nYWJj)\r\n",
            "OK",
            false,
        ),
        (
            "* 1 FETCH (UID 7 BODY[2.1]<3> {4}\r\nYWJj)\r\n",
            "OK",
            false,
        ),
        ("* 1 FETCH (UID 7 BODY[2.1]<0> {3}\r\nYWJ)\r\n", "OK", false),
        (
            "* 1 FETCH (UID 7 BODY[2.1]<0> {4}\r\nYWJj)\r\n",
            "OK [UIDVALIDITY 8]",
            false,
        ),
    ] {
        let (mut session, server) = fixture(data, completion).await;
        let result = fetch_chunk(&mut session, snapshot, 7, &[2, 1], 0, 4, true).await;
        if should_succeed {
            assert_eq!(result.unwrap(), b"YWJj");
        } else {
            assert!(result.is_err());
        }
        server.await.unwrap();
    }
}

#[test]
fn nested_ordinary_parts_keep_distinct_sections_and_omit_inline_resources() {
    let raw = b"* 1 FETCH (UID 7 BODYSTRUCTURE (\
        (\"TEXT\" \"PLAIN\" NIL NIL NIL \"8BIT\" 10 1)\
        ((\"APPLICATION\" \"OCTET-STREAM\" (\"NAME\" \"duplicate.bin\") NIL NIL \"BASE64\" 4)\
        (\"APPLICATION\" \"OCTET-STREAM\" (\"NAME\" \"duplicate.bin\") NIL NIL \"8BIT\" 3)\
        (\"IMAGE\" \"PNG\" (\"NAME\" \"inline.png\") \"<cid>\" NIL \"BASE64\" 4)\
        (\"APPLICATION\" \"OCTET-STREAM\" (\"NAME\" \"unsupported.bin\") NIL NIL \"BINARY\" 4) \"MIXED\") \"MIXED\"))\r\n";
    let (_, Response::Fetch(_, attributes)) = Response::from_bytes(raw).unwrap() else {
        panic!("expected FETCH");
    };
    let Some(AttributeValue::BodyStructure(structure)) = attributes.get(1) else {
        panic!("expected BODYSTRUCTURE");
    };
    let list = metadata::collect(structure);
    assert!(list.requires_full);
    assert_eq!(list.attachments.len(), 2);
    assert_eq!(list.attachments[0].section, [2, 1]);
    assert_eq!(list.attachments[1].section, [2, 2]);
    assert!(
        list.attachments
            .iter()
            .all(|item| item.filename == "duplicate.bin")
    );
}

#[test]
fn streamed_decoding_carries_partial_encoding_units_and_rejects_truncation() {
    for (encoding, chunks, expected) in [
        (
            Encoding::Base64,
            [&b"YW"[..], &b"Jj\r\n"[..], &b"ZA=="[..]],
            &b"abcd"[..],
        ),
        (
            Encoding::QuotedPrintable,
            [&b"a=6"[..], &b"2=\r"[..], &b"\ncd"[..]],
            &b"abcd"[..],
        ),
        (
            Encoding::Direct,
            [&b"a\0"[..], &b"b"[..], &b"\xff"[..]],
            &b"a\0b\xff"[..],
        ),
    ] {
        let mut decoder = AttachmentDecoder::new(encoding);
        let mut output = Vec::new();
        for chunk in chunks {
            decoder.push(chunk, &mut output).unwrap();
        }
        assert_eq!(decoder.finish().unwrap(), expected.len() as u64);
        assert_eq!(output, expected);
    }
    let mut truncated = AttachmentDecoder::new(Encoding::Base64);
    truncated.push(b"YWI", &mut Vec::new()).unwrap();
    assert!(truncated.finish().is_err());
}

#[tokio::test]
async fn ingress_rejects_declared_size_before_the_parser_can_allocate() {
    use tokio::io::AsyncReadExt;
    const PREFIX: &[u8] = b"A1 OK harmless {100000000}\r\n";
    let wire = b"A1 OK harmless {100000000}\r\n* 1 FETCH (UID 7 BODY[2.1]<0> {100000000}\r\n";
    let mut inbound = Ingress::new(wire.as_slice(), wire.len());
    inbound.reset(wire.len(), 32);

    let mut prefix = [0; PREFIX.len() + 1];
    inbound.read_exact(&mut prefix).await.unwrap();
    assert_eq!(&prefix[..PREFIX.len()], PREFIX);
    let mut out = [0; 256];
    assert!(inbound.read(&mut out).await.is_err());
    assert!(inbound.exceeded);
}

#[tokio::test]
async fn large_literal_drains_in_bounds_and_a_failed_next_chunk_never_writes() {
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
        for (offset, size, completion) in [(0, CHUNK_SIZE, "OK"), (CHUNK_SIZE, 2, "NO")] {
            line.clear();
            server.read_line(&mut line).await.unwrap();
            let (tag, command) = line.trim_end().split_once(' ').unwrap();
            assert_eq!(
                command,
                format!(
                    "UID FETCH 7 (UID BODY.PEEK[2.1]<{offset}.{}>)",
                    size + u32::from(offset != 0)
                )
            );
            let writer = server.get_mut();
            writer
                .write_all(
                    format!("* 1 FETCH (UID 7 BODY[2.1]<{offset}> {{{size}}}\r\n").as_bytes(),
                )
                .await
                .unwrap();
            writer.write_all(&vec![b'x'; size as usize]).await.unwrap();
            writer
                .write_all(format!(")\r\n{tag} {completion} completed\r\n").as_bytes())
                .await
                .unwrap();
        }
    });
    let mut session = async_imap::Client::new(Ingress::new(client, 1024))
        .login("fixture", "fixture")
        .await
        .unwrap();
    let attachment = ImapRemoteAttachment {
        section: vec![2, 1],
        filename: "file.bin".to_owned(),
        mime_type: "application/octet-stream".to_owned(),
        encoded_size: CHUNK_SIZE + 2,
        encoding: Encoding::Direct,
    };
    let snapshot = ReconcileSnapshot {
        uid_validity: 7,
        highest_modseq: None,
    };
    let mut output = Vec::new();
    let result = download_sections(&mut session, snapshot, 7, &attachment, &mut output).await;
    assert!(
        matches!(result, Err(AppError::Network { code, .. }) if code == "IMAP_ATTACHMENT_SECTION_INVALID")
    );
    assert_eq!(output, vec![b'x'; CHUNK_SIZE as usize]);
    task.await.unwrap();
}
