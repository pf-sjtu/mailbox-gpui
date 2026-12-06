use super::*;
use mailbox_storage::DbService;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::time::{Duration, timeout};

type PageResponse = (u32, u32, &'static str, String, bool);

fn page(first: i64, last: i64) -> String {
    let results: Vec<_> = (last..=first)
        .rev()
        .map(|id| serde_json::json!({"id": id, "subject": format!("Test {id}")}))
        .collect();
    serde_json::json!({ "results": results }).to_string()
}

async fn serve_pages(listener: TcpListener, path: &str, responses: Vec<PageResponse>) {
    for (limit, offset, status, body, truncated) in responses {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        let mut chunk = [0; 1024];
        while !request.ends_with(b"\r\n\r\n") {
            let read = socket.read(&mut chunk).await.unwrap();
            assert!(read > 0 && request.len() < 8192);
            request.extend_from_slice(&chunk[..read]);
        }
        let request = String::from_utf8(request).unwrap();
        assert!(request.starts_with(&format!(
            "GET {path}?limit={limit}&offset={offset} HTTP/1.1\r\n"
        )));
        assert!(
            request
                .to_ascii_lowercase()
                .contains("\r\nauthorization: bearer fixture\r\n")
        );
        let length = body.len() + usize::from(truncated);
        socket
            .write_all(
                format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}")
                    .as_bytes(),
            )
            .await
            .unwrap();
        socket.shutdown().await.unwrap();
    }
    // 多余的请求必须让用例失败，而不是被拒绝连接后恰好返回预期错误。
    assert!(
        timeout(Duration::from_millis(450), listener.accept())
            .await
            .is_err()
    );
}

async fn inbox_fixture(paths: &AppPaths) -> (DbService, Folder) {
    let database = DbService::open_app(paths).unwrap();
    let mut account = crate::tests::account_for_test("temp@example.test");
    account.protocol = ProtocolKind::TempEmail;
    let folder = database
        .write(move |store| {
            store.insert_account(&account)?;
            let (inbox, _) =
                ensure_temp_mail_folders(store, account.id).expect("temporary inbox fixture");
            Ok(inbox)
        })
        .await
        .unwrap();
    (database, folder)
}

#[tokio::test]
async fn inbox_archives_reused_server_id_once_and_keeps_the_original() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(dir.path());
    let (database, inbox) = inbox_fixture(&paths).await;
    let letter = |subject: &str| {
        serde_json::json!({"results": [{
            "id": 1, "subject": subject, "source": "sender@example.test",
            "address": "temp@example.test", "created_at": "2025-01-01 00:00:01",
            "raw": format!("Subject: {subject}\r\n\r\n{subject}")
        }]})
        .to_string()
    };
    for subject in ["First letter", "Replacement letter"] {
        let response = vec![(20, 0, "200 OK", letter(subject), false)];
        assert_eq!(run_inbox(&database, &paths, &inbox, response).await, Ok(1));
    }
    database.shutdown();
    drop(database);
    let database = DbService::open_app(&paths).unwrap();
    assert_eq!(
        run_inbox(
            &database,
            &paths,
            &inbox,
            vec![(20, 0, "200 OK", letter("Replacement letter"), false)]
        )
        .await,
        Ok(0)
    );
    let folder = inbox.id;
    let archived = database
        .read(move |store| {
            let pending = store.list_pending_notification_intents(10)?;
            assert_eq!(pending.len(), 1);
            assert_eq!(pending[0].notification.subject, "Replacement letter");
            store
                .list_message_envelopes_by_folder(folder, 10, 0)?
                .into_iter()
                .map(|message| {
                    Ok((
                        message.subject,
                        store.message_body_ref(message.id)?.unwrap(),
                    ))
                })
                .collect::<mailbox_core::AppResult<Vec<_>>>()
        })
        .await
        .unwrap();
    assert_eq!(archived.len(), 2);
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    for (subject, body) in archived {
        assert_eq!(
            blobs.read(&body).unwrap(),
            format!("Subject: {subject}\r\n\r\n{subject}").as_bytes()
        );
    }
    database.shutdown();
}

#[tokio::test]
async fn inbox_upgrades_a_proven_legacy_checkpoint_without_rescanning_history() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(dir.path());
    let (database, inbox) = inbox_fixture(&paths).await;
    let account = inbox.account_id;
    let folder = inbox.id;
    let legacy = temp_mail_message_id(account, account, 20);
    let raw = "Subject: Previous\r\n\r\nOriginal body";
    let blob_ref = BlobStore::open_app_blobs(&paths)
        .unwrap()
        .put_message_body(legacy, raw.as_bytes())
        .unwrap();
    database
        .write(move |store| {
            let mut message = crate::tests::message_for_test(account, folder, "Previous");
            message.id = legacy;
            message.from = parse_from_address("sender@example.test");
            message.seen = true;
            store.insert_message_envelope(&message)?;
            store.set_message_body_ref(legacy, &blob_ref)?;
            store.mark_folder_delivery_baseline(account, folder)?;
            store.set_protocol_folder_sync_state(
                account,
                folder,
                INBOX_STATE,
                r#"{"initialized":true,"watermark":20,"offset":0}"#,
            )
        })
        .await
        .unwrap();
    let mut rows = vec![
        serde_json::json!({"id": 20, "subject": "Previous", "source": "sender@example.test", "raw": raw}),
    ];
    rows.extend(
        (1..20)
            .rev()
            .map(|id| serde_json::json!({"id":id,"subject":"Previously scanned"})),
    );
    let page = serde_json::json!({"results": rows}).to_string();
    assert_eq!(
        run_inbox(
            &database,
            &paths,
            &inbox,
            vec![(20, 0, "200 OK", page, false)]
        )
        .await,
        Ok(0)
    );
    database
        .read(move |store| {
            let scan: MailScan = serde_json::from_str(
                &store
                    .protocol_folder_sync_state(account, folder, INBOX_STATE)?
                    .unwrap(),
            )
            .unwrap();
            assert!(scan.watermark_version.is_some());
            assert!(store.message_envelope(legacy)?.seen);
            assert_eq!(
                store.list_message_envelopes_by_folder(folder, 40, 0)?.len(),
                1
            );
            Ok(())
        })
        .await
        .unwrap();
    database.shutdown();
}

async fn run_inbox(
    database: &DbService,
    paths: &AppPaths,
    inbox: &Folder,
    responses: Vec<PageResponse>,
) -> Result<usize, String> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(serve_pages(listener, "/api/mails", responses));
    let client =
        mailbox_backends::tempmail::TempMailClient::with_base_url(format!("http://{address}"))
            .unwrap();
    let result = timeout(
        Duration::from_secs(4),
        sync_temp_inbox(
            database,
            paths,
            &client,
            &mut "fixture".to_owned(),
            inbox.account_id,
            inbox,
        ),
    )
    .await
    .unwrap();
    timeout(Duration::from_secs(2), server)
        .await
        .expect("expected GET requests were not received")
        .unwrap();
    result
}

const SENT_FIXTURE_ADDRESS: &str = "temp@example.test";

fn sent_row(id: i64, content: &str) -> serde_json::Value {
    serde_json::json!({
        "id": id,
        "created_at": "2025-01-01 00:00:01",
        "raw": serde_json::json!({
            "to_mail": "recipient@example.test", "subject": "Sent fixture",
            "content": content, "is_html": false,
        }).to_string(),
    })
}

async fn run_sent(
    database: &DbService,
    paths: &AppPaths,
    sent: &Folder,
    responses: Vec<PageResponse>,
) -> Result<usize, String> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(serve_pages(listener, "/api/sendbox", responses));
    let client =
        mailbox_backends::tempmail::TempMailClient::with_base_url(format!("http://{address}"))
            .unwrap();
    let result = timeout(
        Duration::from_secs(4),
        sync_temp_sent(
            database,
            paths,
            &client,
            "fixture",
            SENT_FIXTURE_ADDRESS,
            sent.account_id,
            sent,
        ),
    )
    .await
    .unwrap();
    timeout(Duration::from_secs(2), server)
        .await
        .expect("expected sendbox GET requests were not received")
        .unwrap();
    result
}

async fn sent_fixture(paths: &AppPaths) -> (DbService, Folder) {
    let (database, inbox) = inbox_fixture(paths).await;
    let sent = database
        .read(move |store| {
            Ok(store
                .list_folders(inbox.account_id)?
                .into_iter()
                .find(|folder| folder.special_use == Some(SpecialUse::Sent))
                .expect("temporary sent fixture"))
        })
        .await
        .unwrap();
    (database, sent)
}

#[tokio::test]
async fn sent_malformed_second_page_keeps_durable_cursor_for_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(dir.path());
    let (database, sent) = sent_fixture(&paths).await;
    let mut invalid: serde_json::Value = serde_json::from_str(&page(21, 2)).unwrap();
    invalid["results"][7]["id"] = serde_json::json!("not an integer");
    let error = run_sent(
        &database,
        &paths,
        &sent,
        vec![
            (20, 0, "200 OK", page(40, 21), false),
            (20, 19, "200 OK", invalid.to_string(), false),
        ],
    )
    .await
    .unwrap_err();
    assert!(error.contains("TEMPMAIL_PAGE_INVALID"));

    let account = sent.account_id;
    let folder = sent.id;
    let saved = database
        .read(move |store| {
            let state = store
                .protocol_folder_sync_state(account, folder, SENT_STATE)?
                .unwrap();
            assert_eq!(
                store.list_message_envelopes_by_folder(folder, 50, 0)?.len(),
                20
            );
            Ok(serde_json::from_str::<MailScan>(&state).unwrap())
        })
        .await
        .unwrap();
    assert!(!saved.initialized);
    assert_eq!(saved.watermark, None);
    assert_eq!(saved.anchor, Some(21));
    assert_eq!(saved.next_offset(), 19);
    database.shutdown();
    drop(database);

    let database = DbService::open_app(&paths).unwrap();
    assert_eq!(
        run_sent(
            &database,
            &paths,
            &sent,
            vec![
                (20, 19, "200 OK", page(21, 2), false),
                (20, 38, "200 OK", page(2, 1), false),
            ]
        )
        .await,
        Ok(20)
    );
    database
        .read(move |store| {
            let state = store
                .protocol_folder_sync_state(account, folder, SENT_STATE)?
                .unwrap();
            let scan: MailScan = serde_json::from_str(&state).unwrap();
            assert!(scan.initialized);
            assert_eq!(scan.watermark, Some(40));
            assert_eq!(
                store.list_message_envelopes_by_folder(folder, 50, 0)?.len(),
                40
            );
            Ok(())
        })
        .await
        .unwrap();
    database.shutdown();
}

#[tokio::test]
async fn sent_archives_reused_server_id_once_and_keeps_both_bodies() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(dir.path());
    let (database, sent) = sent_fixture(&paths).await;
    let page = |content| {
        vec![(
            20,
            0,
            "200 OK",
            serde_json::json!({"results": [sent_row(1, content)]}).to_string(),
            false,
        )]
    };
    assert_eq!(
        run_sent(&database, &paths, &sent, page("Original body")).await,
        Ok(1)
    );
    assert_eq!(
        run_sent(&database, &paths, &sent, page("Replacement body")).await,
        Ok(1)
    );
    database.shutdown();
    drop(database);
    let database = DbService::open_app(&paths).unwrap();
    assert_eq!(
        run_sent(&database, &paths, &sent, page("Replacement body")).await,
        Ok(0)
    );

    let folder = sent.id;
    let account = sent.account_id;
    let mut pin_row = sent_row(1, "Replacement body");
    pin_row["status"] = serde_json::json!("delivered");
    let pin_mail =
        mailbox_backends::tempmail::parse_sendbox(&serde_json::json!({"results": [pin_row]}))
            .pop()
            .unwrap();
    let pin_paths = paths.clone();
    database
        .write(move |store| {
            let blobs = BlobStore::open_app_blobs(&pin_paths)?;
            let archived = store.list_message_envelopes_by_folder(folder, 10, 0)?;
            let id = persist_temp_mail_sent(
                store,
                &blobs,
                account,
                folder,
                account,
                SENT_FIXTURE_ADDRESS,
                &pin_mail,
            )
            .expect("manual pin");
            assert!(archived.iter().any(|message| message.id == id));
            let reference = store.message_body_ref(id)?.unwrap();
            assert_eq!(
                blobs.read(&reference)?,
                b"Content-Type: text/plain; charset=utf-8\r\n\r\nReplacement body"
            );
            Ok(())
        })
        .await
        .unwrap();

    let refs = database
        .read(move |store| {
            let archived = store.list_message_envelopes_by_folder(folder, 10, 0)?;
            assert_eq!(archived.len(), 2);
            archived
                .into_iter()
                .map(|message| store.message_body_ref(message.id).map(Option::unwrap))
                .collect::<mailbox_core::AppResult<Vec<_>>>()
        })
        .await
        .unwrap();
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    let mut bodies: Vec<_> = refs
        .iter()
        .map(|body_ref| String::from_utf8(blobs.read(body_ref).unwrap()).unwrap())
        .collect();
    bodies.sort();
    assert_eq!(
        bodies,
        [
            "Content-Type: text/plain; charset=utf-8\r\n\r\nOriginal body",
            "Content-Type: text/plain; charset=utf-8\r\n\r\nReplacement body",
        ]
    );
    database.shutdown();
}

#[tokio::test]
async fn sent_proven_legacy_watermark_reuses_its_archive_without_rescanning() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(dir.path());
    let (database, sent) = sent_fixture(&paths).await;
    let account = sent.account_id;
    let folder = sent.id;
    let legacy = temp_mail_sent_message_id(account, account, 20);
    let body = b"Content-Type: text/plain; charset=utf-8\r\n\r\nPrevious body";
    let reference = BlobStore::open_app_blobs(&paths)
        .unwrap()
        .put_message_body(legacy, body)
        .unwrap();
    database
        .write(move |store| {
            let mut message = crate::tests::message_for_test(account, folder, "Sent fixture");
            message.id = legacy;
            message.from = parse_from_address(SENT_FIXTURE_ADDRESS);
            message.date_epoch = parse_temp_created_at_epoch("2025-01-01 00:00:01");
            message.pinned = true;
            store.insert_message_envelope(&message)?;
            store.set_message_body_ref(legacy, &reference)?;
            store.set_protocol_folder_sync_state(
                account,
                folder,
                SENT_STATE,
                r#"{"initialized":true,"watermark":20,"offset":0}"#,
            )
        })
        .await
        .unwrap();

    let mut rows = vec![sent_row(20, "Previous body")];
    rows.extend((1..20).rev().map(|id| sent_row(id, "Previously scanned")));
    let page = serde_json::json!({"results": rows}).to_string();
    assert_eq!(
        run_sent(
            &database,
            &paths,
            &sent,
            vec![(20, 0, "200 OK", page, false)]
        )
        .await,
        Ok(0)
    );
    database
        .read(move |store| {
            let state = store
                .protocol_folder_sync_state(account, folder, SENT_STATE)?
                .unwrap();
            let scan: MailScan = serde_json::from_str(&state).unwrap();
            assert!(scan.watermark_version.is_some());
            let archived = store.list_message_envelopes_by_folder(folder, 40, 0)?;
            assert_eq!(archived.len(), 1);
            assert_eq!(archived[0].id, legacy);
            assert!(archived[0].pinned);
            Ok(())
        })
        .await
        .unwrap();
    database.shutdown();
}

#[tokio::test]
async fn inbox_retries_truncated_second_page_with_smaller_pages_at_same_cursor() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(dir.path());
    let (database, inbox) = inbox_fixture(&paths).await;
    let result = run_inbox(
        &database,
        &paths,
        &inbox,
        vec![
            (20, 0, "200 OK", page(40, 21), false),
            (20, 19, "200 OK", page(21, 2), true),
            (10, 19, "200 OK", page(21, 12), false),
            (10, 28, "200 OK", page(12, 3), false),
            (10, 37, "200 OK", page(3, 1), false),
        ],
    )
    .await;
    assert_eq!(result, Ok(40));
    let account = inbox.account_id;
    let folder = inbox.id;
    let (scan, ready) = database
        .read(move |store| {
            let scan = store
                .protocol_folder_sync_state(account, folder, INBOX_STATE)?
                .unwrap();
            let subjects: HashSet<_> = store
                .list_message_envelopes_by_folder(folder, 100, 0)?
                .into_iter()
                .map(|mail| mail.subject)
                .collect();
            assert_eq!(subjects, (1..=40).map(|id| format!("Test {id}")).collect());
            Ok((scan, store.folder_delivery_baseline_ready(account, folder)?))
        })
        .await
        .unwrap();
    let scan: MailScan = serde_json::from_str(&scan).unwrap();
    assert!(ready);
    assert_eq!(scan.watermark, Some(40));
    assert_eq!(scan.next_offset(), 0);
    database.shutdown();
}

#[tokio::test]
async fn inbox_limits_read_retry_per_round_and_resumes_at_last_committed_page() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(dir.path());
    let (database, inbox) = inbox_fixture(&paths).await;
    let error = run_inbox(
        &database,
        &paths,
        &inbox,
        vec![
            (20, 0, "200 OK", page(24, 5), true),
            (10, 0, "200 OK", page(24, 15), false),
            (10, 9, "200 OK", page(15, 6), true),
        ],
    )
    .await
    .unwrap_err();
    assert!(error.contains("TEMPMAIL_INBOX_BODY_READ_FAILED"));
    assert!(!error.contains("127.0.0.1"));
    let account = inbox.account_id;
    let folder = inbox.id;
    let scan: MailScan = database
        .read(move |store| {
            assert!(!store.folder_delivery_baseline_ready(account, folder)?);
            let subjects: HashSet<_> = store
                .list_message_envelopes_by_folder(folder, 100, 0)?
                .into_iter()
                .map(|mail| mail.subject)
                .collect();
            assert_eq!(subjects, (15..=24).map(|id| format!("Test {id}")).collect());
            let saved = store
                .protocol_folder_sync_state(account, folder, INBOX_STATE)?
                .unwrap();
            Ok(serde_json::from_str(&saved).unwrap())
        })
        .await
        .unwrap();
    assert_eq!(scan.next_offset(), 9);
    assert_eq!(scan.anchor, Some(15));
    assert_eq!(scan.watermark, None);
    assert_eq!(
        run_inbox(
            &database,
            &paths,
            &inbox,
            vec![(20, 9, "200 OK", page(15, 1), false)]
        )
        .await,
        Ok(14)
    );
    database.shutdown();
}

#[tokio::test]
async fn inbox_keeps_rate_limits_and_malformed_json_out_of_the_retry_path() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(dir.path());
    let (database, inbox) = inbox_fixture(&paths).await;
    for (status, code) in [
        ("429 Too Many Requests", "TEMPMAIL_INBOX_HTTP_STATUS_FAILED"),
        ("200 OK", "TEMPMAIL_INBOX_JSON_INVALID"),
    ] {
        let error = run_inbox(
            &database,
            &paths,
            &inbox,
            vec![(
                20,
                0,
                status,
                "private fixture unauthorized 401".to_owned(),
                false,
            )],
        )
        .await
        .unwrap_err();
        assert!(error.contains(code));
        assert!(!error.contains("private fixture"));
    }
    let (account, folder) = (inbox.account_id, inbox.id);
    database
        .read(move |store| {
            assert!(
                store
                    .protocol_folder_sync_state(account, folder, INBOX_STATE)?
                    .is_none()
            );
            assert!(!store.folder_delivery_baseline_ready(account, folder)?);
            Ok(())
        })
        .await
        .unwrap();
    database.shutdown();
}
