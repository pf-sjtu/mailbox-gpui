use super::{ADDRESS, ADMIN, DESTINATION, JWT};
use crate::{isolated_profile, request};
use axum::{
    Json, Router,
    extract::{OriginalUri, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
};
use mailbox_core::{
    CredentialKind, CredentialTarget, SecretStore, SpecialUse, TempMailLocalAddress,
};
use mailbox_service::{platform::AppHost, sync_commands, tempmail};
use mailbox_storage::{AppSecretStore, BlobStore, MailboxStore};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

type Script = Arc<Mutex<Vec<&'static str>>>;

fn received(id: i64, content: &str) -> Value {
    json!({
        "id": id, "address": ADDRESS, "source":"sender@example.test",
        "created_at":"2026-01-01 00:00:01",
        "raw":format!("From: sender@example.test\r\nTo: {ADDRESS}\r\nSubject: Incoming {id}\r\n\r\n{content}\r\n")
    })
}

fn sent(id: i64, content: &str) -> Value {
    json!({
        "id":id, "created_at":"2026-01-01 00:00:01",
        "raw": json!({
            "to_mail":DESTINATION, "subject":format!("Sent {id}"),
            "content":content, "is_html":false
        }).to_string()
    })
}

async fn worker(
    State(script): State<Script>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
) -> Response {
    assert_eq!(headers["authorization"], format!("Bearer {JWT}"));
    assert!(uri.query().unwrap().contains("offset=0"));
    let mut steps = script.lock().unwrap();
    let step = steps.len();
    let incoming = uri.path() == "/api/mails";
    assert_eq!(incoming, step.is_multiple_of(2), "{uri}");
    steps.push(if incoming { "inbox" } else { "sent" });
    let rows = match step {
        0 | 2 => vec![received(10, "oldinboxarchive")],
        1 | 3 => vec![sent(20, "oldsentarchive")],
        4 | 6 | 8 => vec![
            received(11, "newinboxarchive"),
            received(10, "oldinboxarchive"),
        ],
        5 => return (StatusCode::SERVICE_UNAVAILABLE, "sendbox down").into_response(),
        7 | 9 => vec![sent(21, "newsentarchive"), sent(20, "oldsentarchive")],
        other => panic!("unexpected request {other}: {uri}"),
    };
    Json(json!({"results":rows})).into_response()
}

fn seed_address(paths: &mailbox_core::AppPaths, base: &str) -> (MailboxStore, Uuid) {
    tempmail::tempmail_config_set(request(json!({
        "worker_domain":base, "email_domain":"example.test", "admin_password":ADMIN,
        "auto_grant_send":false
    })))
    .unwrap();
    let store = MailboxStore::open_app_database(paths).unwrap();
    let id = Uuid::new_v4();
    store
        .upsert_temp_address(&TempMailLocalAddress {
            id,
            address: ADDRESS.to_owned(),
            domain: "example.test".to_owned(),
            remote_id: Some(123),
            label: Some("Fixture pinned".to_owned()),
            created_epoch_secs: 100,
        })
        .unwrap();
    AppSecretStore
        .set_secret(
            &CredentialTarget::new(id, CredentialKind::TempEmailJwt),
            JWT,
        )
        .unwrap();
    (store, id)
}

#[tokio::test]
async fn pinned_temp_address_keeps_inbox_progress_when_sent_fails_then_recovers() {
    let Some(paths) = isolated_profile(concat!(
        "b5c_temp_send::b5c_temp_sync::",
        "pinned_temp_address_keeps_inbox_progress_when_sent_fails_then_recovers"
    )) else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let script = Script::default();
    let router = Router::new()
        .route("/api/mails", get(worker))
        .route("/api/sendbox", get(worker))
        .with_state(script.clone());
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        axum::serve(listener, router)
            .with_graceful_shutdown(async {
                let _ = stopped.await;
            })
            .await
            .unwrap();
    });
    let (store, id) = seed_address(&paths, &base);
    for _ in 0..2 {
        let pinned = tempmail::temp_mail_pin_address(request(json!({"temp_address_id":id})))
            .await
            .unwrap();
        assert!(pinned.pinned);
        assert_eq!(pinned.account_id, id.to_string());
        assert_eq!(pinned.address, ADDRESS);
        assert_eq!(pinned.synced_count, 2);
    }
    assert_eq!(store.list_accounts().unwrap().len(), 1);
    let folders = store.list_folders(id).unwrap();
    let folder = |role| {
        folders
            .iter()
            .find(|folder| folder.special_use == Some(role))
            .unwrap()
            .id
    };
    let list = |role| {
        store
            .list_message_envelopes_by_folder(folder(role), 10, 0)
            .unwrap()
    };
    assert_eq!(list(SpecialUse::Inbox).len(), 1);
    assert_eq!(list(SpecialUse::Sent).len(), 1);
    mailbox_service::start_services(AppHost::headless(), true);
    let sync = || sync_commands::account_sync_now(request(json!({"account_id":id})));
    let partial = sync().await.unwrap();
    assert_eq!(partial.total_inserted, 1);
    assert!(partial.folders[0].error.is_none());
    assert!(partial.folders[1].error.as_deref().unwrap().contains("503"));
    assert_eq!(list(SpecialUse::Inbox).len(), 2);
    assert_eq!(list(SpecialUse::Sent).len(), 1);
    let recovery = sync().await.unwrap();
    assert_eq!(recovery.total_inserted, 1);
    assert!(recovery.folders.iter().all(|folder| folder.error.is_none()));
    let replay = sync().await.unwrap();
    assert_eq!(replay.total_inserted, 0);
    assert_eq!(list(SpecialUse::Inbox).len(), 2);
    assert_eq!(list(SpecialUse::Sent).len(), 2);
    for (role, subject, content) in [
        (SpecialUse::Inbox, "Incoming 11", "newinboxarchive"),
        (SpecialUse::Sent, "Sent 21", "newsentarchive"),
    ] {
        let row = list(role)
            .into_iter()
            .find(|row| row.subject == subject)
            .unwrap();
        assert_archived_body(&paths, &store, row.id, content);
    }
    assert_eq!(
        script.lock().unwrap().as_slice(),
        ["inbox", "sent"].repeat(5)
    );
    mailbox_service::shutdown_services();
    stop.send(()).unwrap();
    server.await.unwrap();
}

fn assert_archived_body(
    paths: &mailbox_core::AppPaths,
    store: &MailboxStore,
    id: Uuid,
    content: &str,
) {
    let blobs = BlobStore::open_app_blobs(paths).unwrap();
    let reference = store.message_body_ref(id).unwrap().unwrap();
    let raw = blobs.read(&reference).unwrap();
    let parsed = mail_parser::MessageParser::default().parse(&raw).unwrap();
    assert_eq!(parsed.body_text(0).unwrap().trim(), content);
}
