use super::*;

#[tokio::test]
async fn exchange_cached_mime_repairs_old_preview_offline() {
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(directory.path());
    let database = DbService::open_app(&paths).unwrap();
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    let mut account = crate::tests::account_for_test("reader@example.test");
    account.protocol = ProtocolKind::Exchange;
    let folder =
        crate::tests::folder_for_test(account.id, "Inbox", mailbox_core::SpecialUse::Inbox);
    store.insert_account(&account).unwrap();
    store.insert_folder(&folder).unwrap();
    let mut envelope = crate::tests::message_for_test(account.id, folder.id, "Fixture");
    envelope.snippet = "[cid:poster.png@fixture] ����".to_owned();
    let id = envelope.id;
    store.insert_message_envelope(&envelope).unwrap();
    assert!(
        crate::dtos::MessageEnvelopeDto::from_envelope(envelope.clone())
            .snippet
            .is_empty()
    );
    store.set_ews_item_id(id, "fixture-item").unwrap();
    let raw = b"Content-Type: text/html\r\n\r\n<meta charset=gb2312><p>\xd6\xd0\xce\xc4\xd2\xb3\xbd\xc5</p>";
    let reference = blobs.put_message_body(id, raw).unwrap();
    store.set_message_body_ref(id, &reference).unwrap();
    let stale = complete_body_state(&database, id).await.unwrap();
    store.set_ews_item_id(id, "moved-fixture-item").unwrap();
    store
        .repair_ews_cached_search_document(&stale, id, "", "stalecontent", "")
        .unwrap();
    assert_eq!(
        store.message_envelope(id).unwrap().snippet,
        envelope.snippet
    );
    let cached = try_cached_body(&database, &blobs, id, body_cache::current_epoch(), None)
        .await
        .unwrap()
        .unwrap();
    assert!(!cached.downloaded);
    assert!(cached.html.unwrap().contains("中文页脚"));
    assert_eq!(store.message_envelope(id).unwrap().snippet, "中文页脚");
    assert_eq!(store.search_messages("页脚").unwrap(), [id]);
    assert_eq!(
        store.complete_body_state(id).unwrap().reference.as_deref(),
        Some(reference.as_str())
    );
    assert_eq!(blobs.read(&reference).unwrap(), raw.to_vec());
}
use axum::{
    Json, Router,
    http::HeaderMap,
    routing::{get, post},
};
use mailbox_core::SocketSecurity;
use serde_json::{Value, json};

const TEST_BEARER: &str = "fixture-bearer";

#[cfg(feature = "pop3-loopback-fixture")]
#[path = "protocol_pop3_tls_fixture.rs"]
mod protocol_pop3_tls_fixture;

fn fixture_credentials(id: Uuid, account: &Account) -> Result<ResolvedImapCredentials, String> {
    if id != account.id {
        return Err("夹具账户不匹配".to_owned());
    }
    Ok(ResolvedImapCredentials {
        secret: TEST_BEARER.to_owned(),
        secret_kind: ImapAuthKind::OAuthAccessToken,
    })
}

fn fixture_config(account: &Account, endpoint: MailServerPreset) -> AccountServerConfig {
    AccountServerConfig {
        account_id: account.id,
        source: "manual".to_owned(),
        domain: "example.test".to_owned(),
        incoming: endpoint.clone(),
        outgoing: endpoint,
        auth_hint: "fixture".to_owned(),
        incoming_username: Some("remote-account".to_owned()),
        outgoing_username: None,
    }
}

async fn jmap_fixture_post(headers: HeaderMap, Json(request): Json<Value>) -> Json<Value> {
    assert_eq!(
        headers["authorization"].to_str().unwrap(),
        format!("Bearer {TEST_BEARER}")
    );
    let call = &request["methodCalls"][0];
    assert_eq!(call[1]["accountId"], "remote-account");
    let data = match call[2].as_str().unwrap() {
        "mailboxes" => json!({"list":[{"id":"remote-inbox","name":"Inbox","role":"inbox"}]}),
        "email-state" => json!({"state":"baseline"}),
        "email-query" if call[1]["position"] == 0 => {
            json!({"queryState":"query","ids":["remote-email"]})
        }
        "email-query" => json!({"queryState":"query","ids":[]}),
        "email-get" => {
            json!({"list":[{"id":"remote-email","mailboxIds":{"remote-inbox":true},"keywords":{},"subject":"Mapped MIME"}]})
        }
        "email-blob" => {
            assert_eq!(call[1]["ids"], json!(["remote-email"]));
            json!({"list":[{"id":"remote-email","blobId":"remote-blob"}]})
        }
        "email-changes" => json!({"newState":"baseline","created":[],"updated":[],"destroyed":[]}),
        unexpected => panic!("夹具不接受调用：{unexpected}"),
    };
    Json(json!({"methodResponses":[[call[0], data, call[2]]]}))
}

#[tokio::test]
async fn jmap_account_sync_then_cold_reader_downloads_the_mapped_mime_and_reuses_the_cache() {
    const MIME: &str = "From: fixture@example.test\r\nSubject: Mapped MIME\r\nContent-Type: multipart/mixed; boundary=fixture\r\n\r\n--fixture\r\nContent-Type: text/plain\r\n\r\nJMAP fixture body\r\n--fixture\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=fixture.bin\r\nContent-Transfer-Encoding: base64\r\n\r\nAAEC\r\n--fixture--\r\n";
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = Router::new()
        .route("/api", post(jmap_fixture_post))
        .route(
            "/.well-known/jmap",
            get(|| async {
                Json(serde_json::json!({"downloadUrl": "/blobs/{accountId}/{blobId}/{name}"}))
            }),
        )
        .route(
            "/blobs/remote-account/remote-blob/message.eml",
            get(|headers: HeaderMap| async move {
                assert_eq!(
                    headers["authorization"].to_str().unwrap(),
                    format!("Bearer {TEST_BEARER}")
                );
                MIME
            }),
        );
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(directory.path());
    let database = DbService::open_app(&paths).unwrap();
    let store = Arc::new(Mutex::new(MailboxStore::open_app_database(&paths).unwrap()));
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    let mut account = crate::tests::account_for_test("reader@example.test");
    account.protocol = ProtocolKind::Jmap;
    let endpoint = MailServerPreset {
        host: format!("http://{address}/api"),
        port: address.port(),
        security: SocketSecurity::Ssl,
    };
    {
        let guard = store.lock().unwrap();
        guard.insert_account(&account).unwrap();
        guard
            .upsert_account_server_config(&fixture_config(&account, endpoint))
            .unwrap();
    }

    let (client, token) = crate::sync_commands::jmap_sync::connect_with_credentials(
        &database,
        &account,
        fixture_credentials,
    )
    .await
    .unwrap();
    let report = crate::sync_commands::jmap_sync::sync_jmap_connected(
        None, &database, account.id, client, token,
    )
    .await
    .unwrap();
    assert_eq!(report.total_inserted, 1);
    let message_id = mailbox_backends::jmap::jmap_message_id(account.id, "remote-email");
    assert!(
        complete_body_state(&database, message_id)
            .await
            .unwrap()
            .reference
            .is_none()
    );

    let fetched = download_body(message_id, &account, &store, &database, fixture_credentials)
        .await
        .unwrap();
    assert_eq!(fetched.raw, MIME.as_bytes());
    assert!(fetched.imap_mapping.is_none());
    persist_full_body(&blobs, &store, message_id, &fetched.raw, None).unwrap();
    server.abort();

    let state = complete_body_state(&database, message_id).await.unwrap();
    let cached = read_cached_body(
        &database,
        &blobs,
        message_id,
        &state,
        body_cache::current_epoch(),
        None,
    )
    .await
    .unwrap()
    .unwrap();
    assert!(cached.text.contains("JMAP fixture body"));
    assert!(!cached.downloaded);
    assert_eq!(cached.attachments.len(), 1);
}

#[tokio::test]
async fn pop3_cold_reader_connects_via_pop3_starttls() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let peer = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let mut socket = BufReader::new(socket);
        socket
            .get_mut()
            .write_all(b"+OK fixture\r\n")
            .await
            .unwrap();
        let mut command = String::new();
        socket.read_line(&mut command).await.unwrap();
        assert_eq!(command, "STLS\r\n");
        socket
            .get_mut()
            .write_all(b"-ERR deliberate TLS stop\r\n")
            .await
            .unwrap();
    });
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(directory.path());
    let database = DbService::open_app(&paths).unwrap();
    let store = Arc::new(Mutex::new(MailboxStore::open_app_database(&paths).unwrap()));
    let mut account = crate::tests::account_for_test("reader@example.test");
    account.protocol = ProtocolKind::Pop3Smtp;
    let endpoint = MailServerPreset {
        host: "127.0.0.1".to_owned(),
        port,
        security: SocketSecurity::Starttls,
    };
    {
        let guard = store.lock().unwrap();
        guard.insert_account(&account).unwrap();
        guard
            .upsert_account_server_config(&fixture_config(&account, endpoint))
            .unwrap();
    }
    let result = tokio::time::timeout(
        Duration::from_secs(5),
        download_body(
            Uuid::new_v4(),
            &account,
            &store,
            &database,
            fixture_credentials,
        ),
    )
    .await
    .unwrap();
    assert!(result.is_err_and(|error| error.contains("POP3_COMMAND_FAILED")));
    tokio::time::timeout(Duration::from_secs(2), peer)
        .await
        .unwrap()
        .unwrap();
}
