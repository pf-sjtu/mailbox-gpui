use super::{account, folder, isolated_profile, request};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::IntoResponse as _,
    routing::{delete, get, post},
};
use mailbox_core::{CredentialKind, CredentialTarget, ProtocolKind, SecretStore, SpecialUse};
use mailbox_service::{sync_commands, tempmail};
use mailbox_storage::{AppSecretStore, MailboxStore};
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use uuid::Uuid;

const ADDRESS: &str = "fixture@example.test";
const JWT: &str = "synthetic-loopback-jwt";
const ADMIN: &str = "synthetic-loopback-admin";
const RAW: &str = "From: sender@example.test\r\nTo: fixture@example.test\r\nSubject: office hours\r\nContent-Type: text/plain\r\n\r\nMeet at the library.";

#[derive(Default)]
struct Worker {
    sends: AtomicUsize,
    deletes: AtomicUsize,
}

fn authorized(headers: &HeaderMap) {
    assert_eq!(headers["authorization"], format!("Bearer {JWT}"));
}

fn fixture_mail() -> Value {
    json!({
        "id": 7, "source": "sender@example.test", "address": ADDRESS,
        "subject": "office hours", "created_at": "2026-01-02 03:04:05", "raw": RAW,
    })
}

fn router(worker: Arc<Worker>) -> Router {
    Router::new()
        .route(
            "/open_api/settings",
            get(|| async { Json(json!({"domains": ["example.test"], "version": "fixture"})) }),
        )
        .route(
            "/api/new_address",
            post(|Json(input): Json<Value>| async move {
                assert_eq!(input["name"], "fixture");
                assert_eq!(input["domain"], "example.test");
                Json(json!({"address": ADDRESS, "jwt": JWT}))
            }),
        )
        .route(
            "/api/mails",
            get(|headers: HeaderMap| async move {
                authorized(&headers);
                Json(json!({"results": [fixture_mail()]}))
            }),
        )
        .route(
            "/api/mail/7",
            get(|headers: HeaderMap| async move {
                authorized(&headers);
                Json(fixture_mail())
            }),
        )
        .route(
            "/api/send_mail",
            post(
                |State(worker): State<Arc<Worker>>,
                 headers: HeaderMap,
                 Json(input): Json<Value>| async move {
                    authorized(&headers);
                    assert_eq!(input["to_mail"], ADDRESS);
                    worker.sends.fetch_add(1, Ordering::Relaxed);
                    Json(json!({"status": "ok", "saved": true}))
                },
            ),
        )
        .route(
            "/api/delete_address",
            delete(
                |State(worker): State<Arc<Worker>>, headers: HeaderMap| async move {
                    authorized(&headers);
                    let attempt = worker.deletes.fetch_add(1, Ordering::Relaxed);
                    Json(json!({"success": attempt > 0}))
                },
            ),
        )
        .route(
            "/admin/address",
            get(|headers: HeaderMap| async move {
                assert_eq!(headers["x-admin-auth"], ADMIN);
                Json(json!({"count": 2, "results": [
                    {"id": 11, "address": ADDRESS, "mail_count": 7, "send_count": 1},
                    {"id": 12, "address": "unadopted@example.test", "mail_count": 2}
                ]}))
            }),
        )
        .route(
            "/admin/show_password/11",
            get(|headers: HeaderMap| async move {
                assert_eq!(headers["x-admin-auth"], ADMIN);
                Json(json!({"jwt": JWT}))
            }),
        )
        .route(
            "/admin/delete_address/11",
            delete(|headers: HeaderMap| async move {
                assert_eq!(headers["x-admin-auth"], ADMIN);
                Json(json!({"success": true}))
            }),
        )
        .with_state(worker)
}

#[tokio::test]
async fn admin_search_only_persists_explicitly_adopted_addresses() {
    let Some(paths) =
        isolated_profile("tempmail::admin_search_only_persists_explicitly_adopted_addresses")
    else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = router(Arc::<Worker>::default());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let config = tempmail::tempmail_config_set(request(json!({
        "worker_domain": base, "email_domain": "example.test", "admin_password": ADMIN,
        "auto_grant_send": false
    })))
    .unwrap();
    assert!(config.has_admin_password);
    assert!(
        !std::fs::read_to_string(paths.settings_file())
            .unwrap()
            .contains(ADMIN)
    );
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let search = tempmail::temp_mail_address_search(request(json!({
        "query": "  fixture  ", "limit": 5
    })))
    .await
    .unwrap();
    assert_eq!(search.query, "fixture");
    assert_eq!(search.total, 2);
    assert_eq!(search.items[0].remote_id, Some(11));
    assert!(store.list_temp_addresses().unwrap().is_empty());

    let adopted = tempmail::temp_mail_adopt_address(request(json!({
        "remote_id": 11, "address": ADDRESS, "label": "Fixture review"
    })))
    .await
    .unwrap();
    let id = Uuid::parse_str(&adopted.id).unwrap();
    let target = CredentialTarget::new(id, CredentialKind::TempEmailJwt);
    assert_eq!(
        AppSecretStore.get_secret(&target).unwrap().as_deref(),
        Some(JWT)
    );
    assert_eq!(adopted.label.as_deref(), Some("Fixture review"));
    assert_eq!(store.list_temp_addresses().unwrap().len(), 1);
    let updated = tempmail::temp_mail_address_list().await.unwrap();
    assert_eq!(updated.len(), 1);
    assert_eq!(updated[0].id, adopted.id);
    assert_eq!((updated[0].mail_count, updated[0].send_count), (7, 1));

    assert!(AppSecretStore.delete_secret(&target).unwrap());
    let fetched = tempmail::temp_mail_fetch(request(json!({"temp_address_id": id})))
        .await
        .unwrap();
    assert_eq!(fetched[0].id, 7);
    assert_eq!(
        AppSecretStore.get_secret(&target).unwrap().as_deref(),
        Some(JWT)
    );
    assert!(AppSecretStore.delete_secret(&target).unwrap());
    assert!(
        tempmail::temp_mail_address_delete(request(json!({"id": id})))
            .await
            .unwrap()
    );
    assert!(store.list_temp_addresses().unwrap().is_empty());
    server.abort();
}

#[tokio::test]
async fn loopback_worker_roundtrip_keeps_credential_and_send_state_consistent() {
    let Some(paths) = isolated_profile(
        "tempmail::loopback_worker_roundtrip_keeps_credential_and_send_state_consistent",
    ) else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let worker = Arc::<Worker>::default();
    let app = router(Arc::clone(&worker));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let config = tempmail::tempmail_config_set(request(json!({
        "worker_domain": base, "email_domain": "example.test", "auto_grant_send": false
    })))
    .unwrap();
    assert!(!config.has_admin_password);
    let settings = tempmail::temp_mail_settings(request(json!({})))
        .await
        .unwrap();
    assert_eq!(settings.domains, ["example.test"]);

    let created = tempmail::temp_mail_create_address(request(json!({
        "name": "fixture", "domain": "example.test", "label": "Local address"
    })))
    .await
    .unwrap();
    assert_eq!(created.address, ADDRESS);
    assert_eq!(created.label.as_deref(), Some("Local address"));
    let id = Uuid::parse_str(&created.id).unwrap();
    let target = CredentialTarget::new(id, CredentialKind::TempEmailJwt);
    assert_eq!(
        AppSecretStore.get_secret(&target).unwrap().as_deref(),
        Some(JWT)
    );
    assert!(
        !std::fs::read_to_string(paths.settings_file())
            .unwrap()
            .contains(JWT)
    );
    let mails = tempmail::temp_mail_fetch(request(json!({"temp_address_id": id})))
        .await
        .unwrap();
    assert_eq!(mails[0].id, 7);
    let detail = tempmail::temp_mail_message_detail(request(json!({
        "temp_address_id": id, "mail_id": 7
    })))
    .await
    .unwrap();
    assert!(detail.text.unwrap().contains("Meet at the library."));

    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "saved@example.test", ProtocolKind::Pop3Smtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let pin = || {
        tempmail::temp_mail_pin_to_mailbox(request(json!({
            "temp_address_id": id, "mail_id": 7, "target_account_id": owner.id,
        })))
    };
    let pinned = pin().await.unwrap();
    assert!(pinned.pinned);
    assert_eq!(pin().await.unwrap().message_id, pinned.message_id);
    let cached = sync_commands::message_get_body(request(json!({"message_id": pinned.message_id})))
        .await
        .unwrap();
    assert!(!cached.downloaded);
    assert!(cached.text.contains("Meet at the library."));
    assert_eq!(
        store
            .list_message_envelopes_by_folder(inbox.id, 10, 0)
            .unwrap()
            .len(),
        1
    );

    let intent = Uuid::new_v4();
    let send = || {
        tempmail::temp_mail_send(request(json!({
            "temp_address_id": id, "send_intent_id": intent,
            "to_mail": ADDRESS, "subject": "Fixture reply", "is_html": false, "content": "Thanks."
        })))
    };
    assert_eq!(send().await.unwrap().status, "ok");
    assert_eq!(send().await.unwrap().status, "ok");
    assert_eq!(worker.sends.load(Ordering::Relaxed), 1);
    let remove = || tempmail::temp_mail_address_delete(request(json!({"id": id})));
    assert!(remove().await.is_err());
    assert_eq!(store.list_temp_addresses().unwrap().len(), 1);
    assert_eq!(
        AppSecretStore.get_secret(&target).unwrap().as_deref(),
        Some(JWT)
    );
    assert!(remove().await.unwrap());
    assert!(store.list_temp_addresses().unwrap().is_empty());
    assert!(AppSecretStore.get_secret(&target).unwrap().is_none());
    assert_eq!(
        store
            .list_message_envelopes_by_folder(inbox.id, 10, 0)
            .unwrap()
            .len(),
        1
    );
    server.abort();
}

#[tokio::test]
async fn admin_fallback_requires_proven_rejection_and_ambiguous_send_stays_quarantined() {
    type Calls = Arc<Mutex<Vec<(String, String)>>>;
    let Some(paths) = isolated_profile(
        "tempmail::admin_fallback_requires_proven_rejection_and_ambiguous_send_stays_quarantined",
    ) else {
        return;
    };
    let calls = Calls::default();
    let app = Router::new()
        .route("/api/new_address", post(|| async { Json(json!({"address": ADDRESS, "jwt": JWT})) }))
        .route("/api/send_mail", post(
            |State(calls): State<Calls>, headers: HeaderMap, Json(payload): Json<Value>| async move {
                authorized(&headers);
                let subject = payload["subject"].as_str().unwrap();
                calls.lock().unwrap().push(("jwt".into(), subject.to_owned()));
                if subject == "Explicit rejection" {
                    (StatusCode::BAD_REQUEST, "no balance").into_response()
                } else {
                    assert_eq!(subject, "Ambiguous outcome");
                    (StatusCode::OK, "invalid send receipt").into_response()
                }
            },
        ))
        .route("/admin/send_mail", post(
            |State(calls): State<Calls>, headers: HeaderMap, Json(payload): Json<Value>| async move {
                assert_eq!(headers["x-admin-auth"], ADMIN);
                assert_eq!(payload["from_mail"], ADDRESS);
                assert_eq!(payload["to_mail"], ADDRESS);
                let subject = payload["subject"].as_str().unwrap();
                calls.lock().unwrap().push(("admin".into(), subject.to_owned()));
                Json(json!({"status": "ok", "saved": true}))
            },
        )).with_state(Arc::clone(&calls));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    tempmail::tempmail_config_set(request(json!({
        "worker_domain": base, "email_domain": "example.test", "admin_password": ADMIN,
        "auto_grant_send": false,
    })))
    .unwrap();
    let address = tempmail::temp_mail_create_address(request(json!({
        "name": "fixture", "domain": "example.test",
    })))
    .await
    .unwrap();
    let send = |intent, subject: &str, check| {
        tempmail::temp_mail_send(request(json!({
            "temp_address_id": address.id, "send_intent_id": intent,
            "check_intent_only": check, "to_mail": ADDRESS, "subject": subject,
            "is_html": false, "content": "Synthetic test message",
        })))
    };
    let rejected = Uuid::new_v4();
    let unknown = Uuid::new_v4();
    let fallback = send(rejected, "Explicit rejection", false).await.unwrap();
    assert_eq!(fallback.saved, Some(true));
    assert!(fallback.message.unwrap().contains("管理员代发成功"));
    assert_eq!(
        send(rejected, "Explicit rejection", true)
            .await
            .unwrap()
            .saved,
        Some(true)
    );
    assert!(
        send(unknown, "Ambiguous outcome", false)
            .await
            .unwrap_err()
            .contains("TEMPMAIL_OUTCOME_UNKNOWN")
    );
    for check in [false, true] {
        assert!(
            send(unknown, "Ambiguous outcome", check)
                .await
                .unwrap_err()
                .contains("TEMPMAIL_VERIFICATION_REQUIRED")
        );
    }
    let calls = calls.lock().unwrap();
    let calls: Vec<_> = calls
        .iter()
        .map(|(channel, subject)| (channel.as_str(), subject.as_str()))
        .collect();
    assert_eq!(
        calls,
        [
            ("jwt", "Explicit rejection"),
            ("admin", "Explicit rejection"),
            ("jwt", "Ambiguous outcome")
        ]
    );
    assert!(
        !std::fs::read_to_string(paths.settings_file())
            .unwrap()
            .contains(ADMIN)
    );
    server.abort();
}
