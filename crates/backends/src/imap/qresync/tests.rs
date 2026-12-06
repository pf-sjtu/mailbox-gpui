use super::*;

const SNAPSHOT: ReconcileSnapshot = ReconcileSnapshot {
    uid_validity: 7,
    highest_modseq: Some(23),
};

fn parse(line: &[u8]) -> Response<'_> {
    Response::from_bytes(line).expect("valid IMAP response").1
}

#[test]
fn keeps_large_vanished_as_ranges_and_rejects_uids_outside_snapshot() {
    let mut delta = Delta::default();
    delta.accept(
        &parse(b"* VANISHED (EARLIER) 100:99999\r\n"),
        "INBOX",
        100_000,
        21,
    );
    assert_eq!(delta.vanished, vec![100..=99_999]);
    delta.accept(
        &parse(b"* VANISHED (EARLIER) 100000:100002\r\n"),
        "INBOX",
        100_000,
        21,
    );
    assert!(delta.invalid);
}

#[test]
fn missing_modseq_or_flags_disqualifies_entire_delta() {
    for reply in [
        &b"* 1 FETCH (UID 2 FLAGS (\\Seen))\r\n"[..],
        &b"* 1 FETCH (UID 2 MODSEQ (23))\r\n"[..],
        &b"* 1 FETCH (UID 2 FLAGS (\\Seen) MODSEQ (20))\r\n"[..],
    ] {
        let mut delta = Delta::default();
        delta.accept(&parse(reply), "INBOX", 100, 21);
        assert!(delta.invalid);
    }
}

#[test]
fn missing_earlier_order_or_unexpected_expunge_disqualifies_delta() {
    let mut delta = Delta::default();
    delta.accept(
        &parse(b"* 1 FETCH (UID 2 FLAGS () MODSEQ (23))\r\n"),
        "INBOX",
        100,
        21,
    );
    assert_eq!(delta.flags.len(), 1);
    delta.accept(&parse(b"* VANISHED (EARLIER) 3\r\n"), "INBOX", 100, 21);
    assert!(delta.invalid);
    let mut other = Delta::default();
    other.accept(&parse(b"* 3 EXPUNGE\r\n"), "INBOX", 100, 21);
    assert!(other.invalid);
}

async fn script<C: AsRef<str> + Send + 'static, S: AsRef<str> + Send + 'static>(
    commands: Vec<(C, S, &'static str)>,
) -> (
    async_imap::Session<tokio::io::DuplexStream>,
    tokio::task::JoinHandle<()>,
) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (client, server) = tokio::io::duplex(4096);
    let task = tokio::spawn(async move {
        let mut wire = BufReader::new(server);
        let mut line = String::new();
        wire.read_line(&mut line).await.unwrap();
        let (tag, _) = line.split_once(' ').unwrap();
        wire.get_mut()
            .write_all(format!("{tag} OK auth\r\n").as_bytes())
            .await
            .unwrap();
        for (expected, responses, result) in commands {
            line.clear();
            wire.read_line(&mut line).await.unwrap();
            let (tag, command) = line.trim_end().split_once(' ').unwrap();
            assert_eq!(command, expected.as_ref());
            wire.get_mut()
                .write_all(responses.as_ref().as_bytes())
                .await
                .unwrap();
            wire.get_mut()
                .write_all(format!("{tag} {result} complete\r\n").as_bytes())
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
async fn wire_requires_explicit_enabled_and_reports_large_deletions_without_expansion() {
    let (mut session, task) = script(vec![
        (
            "CAPABILITY",
            "* CAPABILITY IMAP4rev1 ENABLE QRESYNC\r\n",
            "OK",
        ),
        ("ENABLE QRESYNC", "* ENABLED qresync\r\n", "OK"),
        (
            "UID FETCH 1:100000 (UID FLAGS MODSEQ) (CHANGEDSINCE 21 VANISHED)",
            "* VANISHED (EARLIER) 100:99999\r\n* 1 FETCH (UID 2 FLAGS (\\Seen) MODSEQ (23))\r\n",
            "OK",
        ),
    ])
    .await;
    assert!(enable_qresync(&mut session).await.unwrap());
    let update = fetch_delta(&mut session, "INBOX", SNAPSHOT, 100_000, 21)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        update,
        VerifiedImapReconciliation::Delta {
            vanished: vec![100..=99_999],
            flags: vec![ImapUidFlags {
                mailbox: "INBOX".to_owned(),
                uid: 2,
                seen: true,
                flagged: false
            }],
        }
    );
    task.await.unwrap();
}

#[tokio::test]
async fn wire_capability_echo_is_not_enabled_confirmation() {
    let (mut session, task) = script(vec![
        (
            "CAPABILITY",
            "* CAPABILITY IMAP4rev1 ENABLE QRESYNC\r\n",
            "OK",
        ),
        (
            "ENABLE QRESYNC",
            "* CAPABILITY IMAP4rev1 ENABLE QRESYNC\r\n",
            "OK",
        ),
    ])
    .await;
    assert!(!enable_qresync(&mut session).await.unwrap());
    task.await.unwrap();
}

#[tokio::test]
async fn wire_incomplete_delta_is_drained_then_full_snapshot_is_checked() {
    let (mut session, task) = script(vec![
        (
            "UID FETCH 1:10 (UID FLAGS MODSEQ) (CHANGEDSINCE 21 VANISHED)",
            "* VANISHED (EARLIER) 3\r\n* 1 FETCH (UID 2 FLAGS (\\Seen))\r\n",
            "OK",
        ),
        ("UID SEARCH ALL", "* SEARCH 2 4\r\n", "OK"),
        (
            "UID FETCH 1:10 (UID FLAGS)",
            "* 1 FETCH (UID 2 FLAGS ())\r\n* 2 FETCH (UID 4 FLAGS (\\Flagged))\r\n",
            "OK",
        ),
    ])
    .await;
    assert!(
        fetch_delta(&mut session, "INBOX", SNAPSHOT, 10, 21)
            .await
            .unwrap()
            .is_none()
    );
    let full = fetch_verified_full(&mut session, "INBOX", SNAPSHOT, 10, 2)
        .await
        .unwrap();
    let VerifiedImapReconciliation::Full { upper, flags } = full else {
        panic!("full snapshot expected")
    };
    assert_eq!(upper, 10);
    assert_eq!(
        flags.iter().map(|flags| flags.uid).collect::<Vec<_>>(),
        vec![2, 4]
    );
    assert!(flags[1].flagged);
    task.await.unwrap();
}

#[tokio::test]
async fn wire_empty_search_cannot_override_existing_mailbox_snapshot() {
    for responses in ["", "* SEARCH\r\n"] {
        let (mut session, task) = script(vec![("UID SEARCH ALL", responses, "OK")]).await;
        assert!(
            fetch_verified_full(&mut session, "INBOX", SNAPSHOT, 1000, 12)
                .await
                .is_err()
        );
        task.await.unwrap();
    }
}

#[tokio::test]
async fn wire_changed_uidvalidity_aborts_delta_and_full_reconciliation() {
    const DELTA: &str = "UID FETCH 1:10 (UID FLAGS MODSEQ) (CHANGEDSINCE 21 VANISHED)";
    const SEARCH: &str = "UID SEARCH ALL";
    const FULL_FLAGS: &str = "UID FETCH 1:10 (UID FLAGS)";
    let assert_epoch_error = |result: AppResult<Option<VerifiedImapReconciliation>>| {
        assert!(
            matches!(result, Err(AppError::Network { code, .. }) if code == "IMAP_RECONCILE_UIDVALIDITY_CHANGED")
        );
    };

    let (mut session, task) = script(vec![(
        DELTA,
        "* VANISHED (EARLIER) 3\r\n* OK [UIDVALIDITY 8] UID epoch changed\r\n",
        "OK",
    )])
    .await;
    assert_epoch_error(fetch_delta(&mut session, "INBOX", SNAPSHOT, 10, 21).await);
    task.await.unwrap();

    let (mut session, task) = script(vec![(SEARCH, "* SEARCH\r\n", "OK [UIDVALIDITY 8]")]).await;
    assert_epoch_error(
        fetch_verified_full(&mut session, "INBOX", SNAPSHOT, 10, 0)
            .await
            .map(Some),
    );
    task.await.unwrap();

    let (mut session, task) = script(vec![
        (SEARCH, "* SEARCH 2\r\n", "OK [UIDVALIDITY 7]"),
        (
            FULL_FLAGS,
            "* 1 FETCH (UID 2 FLAGS ())\r\n",
            "OK [UIDVALIDITY 8]",
        ),
    ])
    .await;
    assert_epoch_error(
        fetch_verified_full(&mut session, "INBOX", SNAPSHOT, 10, 1)
            .await
            .map(Some),
    );
    task.await.unwrap();
}

#[tokio::test]
async fn wire_conflicting_modseq_aborts_snapshot_without_delta_fallback() {
    for (responses, completion) in [
        ("* OK [NOMODSEQ] mailbox has no modseq\r\n", "OK"),
        ("", "OK [NOMODSEQ]"),
        ("", "OK [HIGHESTMODSEQ 20]"),
    ] {
        let (mut session, task) = script(vec![(
            "UID FETCH 1:10 (UID FLAGS MODSEQ) (CHANGEDSINCE 21 VANISHED)",
            responses,
            completion,
        )])
        .await;
        assert!(matches!(
            fetch_delta(&mut session, "INBOX", SNAPSHOT, 10, 21).await,
            Err(AppError::Network { code, .. }) if code == "IMAP_RECONCILE_MODSEQ_CHANGED"
        ));
        task.await.unwrap();
    }
}

#[tokio::test]
async fn wire_envelope_commands_require_confirmed_terminal_success() {
    let (mut fetch_session, fetch_task) = script(vec![(
        "UID FETCH 11:11 (UID FLAGS INTERNALDATE ENVELOPE RFC822.SIZE)",
        "* 1 FETCH (UID 11 FLAGS (\\Seen))\r\n",
        "NO",
    )])
    .await;
    let fetched = fetch::checked::envelopes(&mut fetch_session, SNAPSHOT, "INBOX", "11:11").await;
    fetch_task.await.unwrap();

    let (mut search_session, search_task) = script(vec![(
        "UID SEARCH SINCE 01-Jan-2024",
        "* SEARCH 11\r\n",
        "BAD",
    )])
    .await;
    let searched = fetch::checked::search_since(&mut search_session, SNAPSHOT, "01-Jan-2024").await;
    search_task.await.unwrap();

    assert!(fetched.is_err());
    assert!(searched.is_err());
}

#[tokio::test]
async fn wire_envelope_fields_require_the_selected_uid_namespace() {
    const COMMAND: &str = "UID FETCH 11:11 (UID FLAGS INTERNALDATE ENVELOPE RFC822.SIZE)";
    const ENVELOPES: &str = concat!(
        "* 1 FETCH (UID 11 FLAGS (\\Seen \\Flagged) INTERNALDATE \"01-Jan-2024 00:30:00 +0800\" ",
        "ENVELOPE (\"Tue, 1 Apr 2025 10:00:00 +0000\" \"Test subject\" ((\"Sender\" NIL \"a\" \"example.test\")) NIL NIL NIL NIL NIL ",
        "\"<parent@example.test>\" \"<id@example.test>\") RFC822.SIZE 4194304)\r\n",
    );
    let (mut session, task) = script(vec![(COMMAND, ENVELOPES, "OK [UIDVALIDITY 7]")]).await;
    let rows = fetch::checked::envelopes(&mut session, SNAPSHOT, "INBOX", "11:11")
        .await
        .unwrap();
    let [envelope] = rows.as_slice() else {
        panic!("expected one envelope");
    };
    assert_eq!(envelope.uid, 11);
    assert!(envelope.seen && envelope.flagged);
    assert_eq!(envelope.subject.as_deref(), Some("Test subject"));
    assert_eq!(envelope.from_display_name.as_deref(), Some("Sender"));
    assert_eq!(envelope.from_address.as_deref(), Some("a@example.test"));
    assert_eq!(
        envelope.in_reply_to.as_deref(),
        Some("<parent@example.test>")
    );
    assert_eq!(
        envelope.rfc_message_id.as_deref(),
        Some("<id@example.test>")
    );
    assert_eq!(envelope.date_epoch, Some(1_704_040_200));
    assert_eq!(envelope.wire_size, Some(4_194_304));
    task.await.unwrap();

    let (mut session, task) = script(vec![(COMMAND, ENVELOPES, "OK [UIDVALIDITY 8]")]).await;
    assert!(matches!(
        fetch::checked::envelopes(&mut session, SNAPSHOT, "INBOX", "11:11").await,
        Err(AppError::Network { code, .. }) if code == "IMAP_RECONCILE_UIDVALIDITY_CHANGED"
    ));
    task.await.unwrap();
}

#[tokio::test]
async fn wide_rfc822_size_preserves_checked_envelope_literal_and_flags() {
    const COMMAND: &str = "UID FETCH 11:11 (UID FLAGS INTERNALDATE ENVELOPE RFC822.SIZE)";
    const SUBJECT: &str = "literal RFC822.SIZE 18446744073709551616 stays exact";
    for (wire_size, accepted) in [
        (None, true),
        (Some(4_294_967_295u64), true),
        (Some(4_294_967_296), true),
        (Some(9_223_372_036_854_775_807), true),
        (Some(9_223_372_036_854_775_808), false),
        (Some(u64::MAX), false),
    ] {
        let size = wire_size.map_or_else(String::new, |n| format!(" RFC822.SIZE {n}"));
        let line = format!(
            "* 1 FETCH (UID 11 FLAGS (\\Seen \\Flagged) ENVELOPE (NIL {{{}}}\r\n{SUBJECT} NIL NIL NIL NIL NIL NIL NIL NIL){size})\r\n",
            SUBJECT.len()
        );
        let (mut session, task) = script(vec![(COMMAND, line, "OK [UIDVALIDITY 7]")]).await;
        let rows = fetch::checked::envelopes(&mut session, SNAPSHOT, "INBOX", "11:11").await;
        if accepted {
            let rows = rows.unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].uid, 11);
            assert!(rows[0].seen && rows[0].flagged);
            assert_eq!(rows[0].subject.as_deref(), Some(SUBJECT));
            assert_eq!(rows[0].wire_size, wire_size);
        } else {
            assert!(rows.is_err());
        }
        task.await.unwrap();
    }
}

#[tokio::test]
async fn wide_rfc822_size_reaches_legacy_and_minimal_envelope_paths() {
    let (mut session, task) = script(vec![
        (
            "UID FETCH 11:11 (UID FLAGS INTERNALDATE ENVELOPE RFC822.SIZE)",
            "* 1 FETCH (UID 11 FLAGS (\\Seen) ENVELOPE (NIL \"legacy\" NIL NIL NIL NIL NIL NIL NIL NIL) RFC822.SIZE 4294967296)\r\n",
            "OK",
        ),
        (
            "UID FETCH 11:11 (UID FLAGS INTERNALDATE RFC822.SIZE BODY.PEEK[HEADER])",
            "* 1 FETCH (UID 11 FLAGS (\\Flagged) RFC822.SIZE 9223372036854775807 BODY[HEADER] {2}\r\n\r\n)\r\n",
            "OK",
        ),
    ]).await;
    let legacy = session
        .uid_fetch("11:11", ENVELOPE_FETCH_ITEMS)
        .await
        .unwrap()
        .try_collect::<Vec<_>>()
        .await
        .unwrap();
    let legacy = imap_envelope_from_fetch("INBOX", &legacy[0]).unwrap();
    assert_eq!(legacy.wire_size, Some(4_294_967_296));
    assert_eq!(legacy.subject.as_deref(), Some("legacy"));
    assert!(legacy.seen);
    let minimal = session
        .uid_fetch("11:11", MINIMAL_FETCH_ITEMS)
        .await
        .unwrap()
        .try_collect::<Vec<_>>()
        .await
        .unwrap();
    let minimal = imap_envelope_minimal_from_fetch("INBOX", &minimal[0]).unwrap();
    assert_eq!(minimal.wire_size, Some(9_223_372_036_854_775_807));
    assert!(minimal.flagged);
    task.await.unwrap();
}

#[tokio::test]
#[ignore = "测量本地模拟 IMAP 传输和解析开销"]
async fn wire_sparse_reconcile_scale_10k_and_100k() {
    use std::{fmt::Write, time::Instant};
    for messages in [10_000u32, 100_000] {
        // 同一个邮箱只有 UID 2 的已读标志变化。全量和增量最终应用相同的标记值。
        let mut search = String::from("* SEARCH");
        let mut rows = String::new();
        for uid in 1..=messages {
            write!(search, " {uid}").unwrap();
            let flags = if uid == 2 { "\\Seen" } else { "" };
            write!(rows, "* {uid} FETCH (UID {uid} FLAGS ({flags}))\r\n").unwrap();
        }
        search.push_str("\r\n");
        let full_response_bytes = search.len() + rows.len();
        let started = Instant::now();
        let (mut full_session, full_task) = script(vec![
            ("UID SEARCH ALL".to_owned(), search, "OK"),
            (format!("UID FETCH 1:{messages} (UID FLAGS)"), rows, "OK"),
        ])
        .await;
        let full = fetch_verified_full(&mut full_session, "INBOX", SNAPSHOT, messages, messages)
            .await
            .unwrap();
        let full_time = started.elapsed();
        full_task.await.unwrap();
        let VerifiedImapReconciliation::Full { flags, .. } = full else {
            panic!("expected verified full snapshot")
        };
        assert_eq!(flags.len(), messages as usize);
        assert!(flags[1].seen);
        let changed_reply = "* 2 FETCH (UID 2 FLAGS (\\Seen) MODSEQ (22))\r\n";
        let started = Instant::now();
        let (mut delta_session, delta_task) = script(vec![(
            format!("UID FETCH 1:{messages} (UID FLAGS MODSEQ) (CHANGEDSINCE 21 VANISHED)"),
            changed_reply,
            "OK",
        )])
        .await;
        let delta = fetch_delta(&mut delta_session, "INBOX", SNAPSHOT, messages, 21)
            .await
            .unwrap()
            .unwrap();
        let delta_time = started.elapsed();
        delta_task.await.unwrap();
        let VerifiedImapReconciliation::Delta { vanished, flags } = delta else {
            panic!("expected verified delta")
        };
        assert!(vanished.is_empty());
        assert_eq!(flags.len(), 1);
        assert!(flags[0].seen);
        println!(
            "messages={messages} full_commands=2 delta_commands=1 full_response_bytes={full_response_bytes} delta_response_bytes={} full_local_us={} delta_local_us={}",
            changed_reply.len(),
            full_time.as_micros(),
            delta_time.as_micros()
        );
    }
}
