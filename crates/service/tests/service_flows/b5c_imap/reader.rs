use super::{Imaps, OPEN_INBOX, Step, assert_unread, configure, mapped_message};
use crate::{isolated_profile, request};
use mailbox_service::{platform::AppHost, sync_commands as sync};
use mailbox_storage::BlobStore;
use serde_json::json;

const PREVIEW_METADATA: Step<'static> = (
    "UID FETCH 42 (UID BODYSTRUCTURE RFC822.SIZE)",
    "* 2 FETCH (UID 42 BODYSTRUCTURE (\"TEXT\" \"PLAIN\" NIL NIL NIL \"7BIT\" 12 1) RFC822.SIZE 4194304)\r\n",
    "OK metadata",
);

const PREVIEW_HEADER: &str = "Subject: Fixture\r\nContent-Type: text/plain\r\n\r\n";
const PREVIEW_BODY: &str = "preview text";

#[tokio::test]
async fn adaptive_imap_reader_caches_preview_without_marking_read_or_storing_full_body() {
    let Some(paths) = isolated_profile(concat!(
        "b5c_imap::reader::",
        "adaptive_imap_reader_caches_preview_without_marking_read_or_storing_full_body"
    )) else {
        return;
    };
    let response = format!(
        "* 2 FETCH (UID 42 BODY[HEADER] {{{}}}\r\n{PREVIEW_HEADER} BODY[1]<0> {{{}}}\r\n{PREVIEW_BODY})\r\n",
        PREVIEW_HEADER.len(),
        PREVIEW_BODY.len()
    );
    let fixture = Imaps::start(&[&[
        OPEN_INBOX,
        PREVIEW_METADATA,
        (
            "UID FETCH 42 (BODY.PEEK[HEADER] BODY.PEEK[1]<0.2097152>)",
            &response,
            "OK preview",
        ),
    ]]);
    let (store, owner, inbox) = configure(&paths, fixture.port);
    let id = mapped_message(&store, &inbox, 42).message_id;
    mailbox_service::start_services(AppHost::headless(), true);
    for _ in 0..2 {
        let value = sync::message_open_reader(request(json!({"message_id": id})))
            .await
            .unwrap();
        let sync::ReaderBodyResult::Preview { preview } = value else {
            panic!("大邮件应仅打开可缓存的轻正文");
        };
        assert_eq!(preview.text.trim(), PREVIEW_BODY);
        assert!(!preview.full_body_unavailable);
        assert_unread(&store, id);
        assert!(matches!(
            store.message_body_ref_state(id).unwrap(),
            Some((_, true))
        ));
    }
    assert_eq!(
        store.imap_message_wire_metadata(id).unwrap(),
        Some((owner.id, Some(4_194_304)))
    );
    assert!(store.cached_imap_partial_body_ref(id).unwrap().is_some());
    mailbox_service::shutdown_services();
    fixture.finish();
}

const ATTACHMENT_METADATA: Step<'static> = (
    "UID FETCH 42 (UID BODYSTRUCTURE)",
    concat!(
        "* 2 FETCH (UID 42 BODYSTRUCTURE ((\"TEXT\" \"PLAIN\" NIL NIL NIL \"7BIT\" 4 1)",
        "(\"APPLICATION\" \"OCTET-STREAM\" NIL NIL NIL \"BASE64\" 4 NIL ",
        "(\"ATTACHMENT\" (\"FILENAME\" \"report.bin\"))) \"MIXED\"))\r\n"
    ),
    "OK metadata",
);

#[tokio::test]
async fn imap_attachment_grant_is_scoped_and_downloads_only_the_verified_section() {
    let Some(paths) = isolated_profile(concat!(
        "b5c_imap::reader::",
        "imap_attachment_grant_is_scoped_and_downloads_only_the_verified_section"
    )) else {
        return;
    };
    let fixture = Imaps::start(&[
        &[OPEN_INBOX, ATTACHMENT_METADATA],
        &[OPEN_INBOX, ATTACHMENT_METADATA],
        &[
            OPEN_INBOX,
            ATTACHMENT_METADATA,
            (
                "UID FETCH 42 (UID BODY.PEEK[2]<0.5>)",
                "* 2 FETCH (UID 42 BODY[2]<0> {4}\r\nYWJj)\r\n",
                "OK section",
            ),
        ],
    ]);
    let (store, _, inbox) = configure(&paths, fixture.port);
    let id = mapped_message(&store, &inbox, 42).message_id;
    let other = mapped_message(&store, &inbox, 41).message_id;
    mailbox_service::start_services(AppHost::headless(), true);
    let list =
        || sync::attachment::remote::message_attachment_list(request(json!({"message_id": id})));
    let initial = list().await.unwrap();
    assert!(!initial.requires_full);
    assert_eq!(initial.attachments.len(), 1);
    let attachment = &initial.attachments[0];
    assert_eq!(attachment.filename, "report.bin");
    assert_eq!(attachment.mime_type, "application/octet-stream");
    assert_eq!(attachment.encoded_size, 4);
    let grant = attachment.remote_attachment_id;
    assert_eq!(
        list().await.unwrap().attachments[0].remote_attachment_id,
        grant
    );
    let output = tempfile::tempdir().unwrap();
    let destination = output.path().join("selected.bin");
    let save = |message_id| {
        sync::attachment::message_attachment_save_as(
            request(json!({
                "message_id": message_id, "filename": "report.bin", "remote_attachment_id": grant
            })),
            destination.clone(),
        )
    };
    assert!(matches!(
        save(other).await,
        Err(mailbox_core::AppError::Validation { code, .. }) if code == "ATTACHMENT_REMOTE_EXPIRED"
    ));
    assert!(!destination.exists());
    let saved = save(id).await.unwrap();
    assert_eq!(std::path::Path::new(&saved.path), destination);
    assert_eq!(std::fs::read(destination).unwrap(), b"abc");
    assert_unread(&store, id);
    assert_unread(&store, other);
    assert!(store.message_body_ref(id).unwrap().is_none());
    assert!(store.message_body_ref(other).unwrap().is_none());
    mailbox_service::shutdown_services();
    fixture.finish();
}

const MIME: &str = concat!(
    "From: sender@example.test\r\nSubject: Small fixture\r\n",
    "Message-ID: <verified-small@example.test>\r\n",
    "Content-Type: text/plain; charset=UTF-8\r\n\r\n",
    "Verified full text\r\n"
);

#[tokio::test]
async fn unknown_imap_size_publishes_complete_mime_after_a_small_verified_size() {
    let Some(paths) = isolated_profile(
        "b5c_imap::reader::unknown_imap_size_publishes_complete_mime_after_a_small_verified_size",
    ) else {
        return;
    };
    let metadata = format!(
        "* 2 FETCH (UID 42 BODYSTRUCTURE (\"TEXT\" \"PLAIN\" NIL NIL NIL \"7BIT\" 18 1) RFC822.SIZE {})\r\n",
        MIME.len()
    );
    let body = format!("* 2 FETCH (UID 42 BODY[] {{{}}}\r\n{MIME})\r\n", MIME.len());
    let fixture = Imaps::start(&[&[
        OPEN_INBOX,
        (
            "UID FETCH 42 (UID BODYSTRUCTURE RFC822.SIZE)",
            &metadata,
            "OK metadata",
        ),
        ("UID FETCH 42 BODY.PEEK[]", &body, "OK complete body"),
    ]]);
    let (store, owner, inbox) = configure(&paths, fixture.port);
    let id = mapped_message(&store, &inbox, 42).message_id;
    mailbox_service::start_services(AppHost::headless(), true);
    for _ in 0..2 {
        let value = sync::message_open_reader(request(json!({"message_id":id})))
            .await
            .unwrap();
        let sync::ReaderBodyResult::Body { body } = value else {
            panic!("verified small message must open as complete MIME");
        };
        assert_eq!(body.text.trim(), "Verified full text");
    }
    let (reference, partial) = store.message_body_ref_state(id).unwrap().unwrap();
    assert!(!partial);
    assert_eq!(
        BlobStore::open_app_blobs(&paths)
            .unwrap()
            .read(&reference)
            .unwrap(),
        MIME.as_bytes()
    );
    assert_eq!(
        store.imap_message_wire_metadata(id).unwrap(),
        Some((owner.id, Some(MIME.len() as u64)))
    );
    assert_unread(&store, id);
    mailbox_service::shutdown_services();
    fixture.finish();
}

#[tokio::test]
async fn imap_reader_rejects_changed_uidvalidity_without_fetching_or_persisting_a_body() {
    let Some(paths) = isolated_profile(concat!(
        "b5c_imap::reader::",
        "imap_reader_rejects_changed_uidvalidity_without_fetching_or_persisting_a_body"
    )) else {
        return;
    };
    let fixture = Imaps::start(&[&[(
        "EXAMINE \"INBOX\"",
        "* 1 EXISTS\r\n* OK [UIDVALIDITY 8] changed\r\n* OK [UIDNEXT 43] next\r\n",
        "OK [READ-ONLY] selected",
    )]]);
    let (store, _, inbox) = configure(&paths, fixture.port);
    let mapping = mapped_message(&store, &inbox, 42);
    let id = mapping.message_id;
    mailbox_service::start_services(AppHost::headless(), true);
    let outcome = sync::message_open_reader(request(json!({"message_id":id}))).await;
    assert!(matches!(outcome, Err(error) if error.contains("UIDVALIDITY")));
    assert!(store.message_body_ref(id).unwrap().is_none());
    assert_eq!(store.imap_uid_by_message_id(id).unwrap(), Some(mapping));
    assert_unread(&store, id);
    mailbox_service::shutdown_services();
    fixture.finish();
}
