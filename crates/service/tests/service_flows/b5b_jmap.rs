use super::{account, isolated_profile, request};
use axum::{
    Json, Router,
    extract::State,
    http::HeaderMap,
    routing::{get, post},
};
use mailbox_core::{
    AccountServerConfig, AppConfig, CredentialKind, CredentialTarget, MailServerPreset,
    ProtocolKind, SecretStore, SocketSecurity, SyncPreferences,
};
use mailbox_service::{
    platform::AppHost,
    sync_commands::{self, ReaderBodyResult},
};
use mailbox_storage::{AppSecretStore, BlobStore, MailboxStore};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const TOKEN: &str = "fixture-jmap-token";

#[path = "b5c_jmap.rs"]
mod b5c_jmap;
#[path = "b5c_jmap_write.rs"]
mod b5c_jmap_write;
const MIME: &str = concat!(
    "From: sender@example.test\r\nTo: local@example.test\r\n",
    "Subject: Jmap removal fixture\r\nContent-Type: text/plain; charset=UTF-8\r\n\r\n",
    "uniquebodytoken\r\n",
);

#[derive(Default)]
struct Observation {
    requests: Vec<String>,
    downloads: usize,
    destroyed: bool,
}

type Fixture = Arc<Mutex<Observation>>;

async fn jmap_response(
    State(fixture): State<Fixture>,
    headers: HeaderMap,
    Json(request): Json<Value>,
) -> Json<Value> {
    assert_eq!(headers["authorization"], format!("Bearer {TOKEN}"));
    let call = &request["methodCalls"][0];
    assert_eq!(call[1]["accountId"], "fixture-account");
    let tag = call[2].as_str().unwrap();
    let destroyed = {
        let mut fixture = fixture.lock().unwrap();
        fixture.requests.push(tag.to_owned());
        fixture.destroyed
    };
    let response = match tag {
        "mailboxes" => json!({"list":[{"id":"inbox","name":"Inbox","role":"inbox"}]}),
        "email-state" => json!({"state":"initial-state"}),
        "email-query" if call[1]["position"] == 0 => {
            json!({"queryState":"query","ids":["fixture-email"]})
        }
        "email-query" => json!({"queryState":"query","ids":[]}),
        "email-get" => json!({"list":[{
            "id":"fixture-email","mailboxIds":{"inbox":true},"keywords":{},
            "subject":"Jmap removal fixture"
        }]}),
        "email-blob" => {
            assert_eq!(call[1]["ids"], json!(["fixture-email"]));
            json!({"list":[{"id":"fixture-email","blobId":"raw-mime"}]})
        }
        "email-changes" if destroyed => {
            assert_eq!(call[1]["sinceState"], "initial-state");
            json!({"newState":"after-removal","created":[],"updated":[],"destroyed":["fixture-email"]})
        }
        "email-changes" => {
            json!({"newState":"initial-state","created":[],"updated":[],"destroyed":[]})
        }
        unexpected => panic!("unexpected JMAP request: {unexpected}"),
    };
    Json(json!({"methodResponses":[[call[0],response,tag]]}))
}

fn router(fixture: Fixture) -> Router {
    Router::new()
        .route("/api", post(jmap_response))
        .route(
            "/.well-known/jmap",
            get(|| async { Json(json!({"downloadUrl":"/blobs/{accountId}/{blobId}/{name}"})) }),
        )
        .route(
            "/blobs/fixture-account/raw-mime/message.eml",
            get(
                |State(fixture): State<Fixture>, headers: HeaderMap| async move {
                    assert_eq!(headers["authorization"], format!("Bearer {TOKEN}"));
                    fixture.lock().unwrap().downloads += 1;
                    MIME
                },
            ),
        )
        .with_state(fixture)
}

fn configure_account(
    paths: &mailbox_core::AppPaths,
    address: std::net::SocketAddr,
) -> (MailboxStore, mailbox_core::Account) {
    let config = AppConfig {
        sync: Some(SyncPreferences {
            auto_sync_enabled: false,
            ..SyncPreferences::default()
        }),
        ..AppConfig::default()
    };
    config.save_to_paths(paths).unwrap();
    let store = MailboxStore::open_app_database(paths).unwrap();
    let owner = account(&store, "jmap@example.test", ProtocolKind::Jmap);
    let endpoint = MailServerPreset {
        host: format!("http://{address}/api"),
        port: address.port(),
        security: SocketSecurity::Ssl,
    };
    store
        .upsert_account_server_config(&AccountServerConfig {
            account_id: owner.id,
            source: "manual".to_owned(),
            domain: "example.test".to_owned(),
            incoming: endpoint.clone(),
            outgoing: endpoint,
            auth_hint: "fixture".to_owned(),
            incoming_username: Some("fixture-account".to_owned()),
            outgoing_username: None,
        })
        .unwrap();
    AppSecretStore
        .set_secret(
            &CredentialTarget::new(owner.id, CredentialKind::ImapPassword),
            TOKEN,
        )
        .unwrap();
    (store, owner)
}

#[tokio::test]
async fn jmap_delta_drops_destroyed_mail_and_removes_only_its_cached_mime() {
    let Some(paths) = isolated_profile(concat!(
        "b5b_jmap::",
        "jmap_delta_drops_destroyed_mail_and_removes_only_its_cached_mime"
    )) else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let fixture = Fixture::default();
    let app = router(fixture.clone());
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = stopped.await;
            })
            .await
            .unwrap();
    });
    let (store, owner) = configure_account(&paths, address);
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    mailbox_service::start_services(AppHost::headless(), true);
    let synchronize = || sync_commands::account_sync_now(request(json!({"account_id":owner.id})));

    let first = synchronize().await.unwrap();
    assert_eq!(first.total_inserted, 1);
    let id = mailbox_backends::jmap::jmap_message_id(owner.id, "fixture-email");
    let opened = sync_commands::message_open_reader(request(json!({"message_id":id})))
        .await
        .unwrap();
    let ReaderBodyResult::Body { body } = opened else {
        panic!("expected a full JMAP body");
    };
    assert!(body.text.contains("uniquebodytoken"));
    let reference = store.message_body_ref(id).unwrap().unwrap();
    assert_eq!(blobs.read(&reference).unwrap(), MIME.as_bytes());
    assert_eq!(store.search_messages("uniquebodytoken").unwrap().len(), 1);
    let unrelated = blobs
        .put_message_body(uuid::Uuid::new_v4(), b"unrelated cached data")
        .unwrap();

    let calls_before_delta = {
        let mut fixture = fixture.lock().unwrap();
        fixture.destroyed = true;
        fixture.requests.len()
    };
    let second = synchronize().await.unwrap();
    assert_eq!(second.total_inserted, 0);
    assert!(store.message_envelope(id).is_err());
    assert_eq!(
        store
            .jmap_account_state(owner.id)
            .unwrap()
            .unwrap()
            .email_state
            .as_deref(),
        Some("after-removal")
    );
    assert!(store.search_messages("uniquebodytoken").unwrap().is_empty());
    assert!(!blobs.root().join(reference).exists());
    assert_eq!(blobs.read(&unrelated).unwrap(), b"unrelated cached data");
    {
        let observation = fixture.lock().unwrap();
        assert_eq!(observation.downloads, 1);
        assert_eq!(
            &observation.requests[calls_before_delta..],
            ["mailboxes", "email-changes"]
        );
    }
    stop.send(()).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap();
}
