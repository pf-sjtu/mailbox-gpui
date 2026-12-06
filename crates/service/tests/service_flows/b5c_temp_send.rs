use super::{isolated_profile, request};
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use mailbox_core::{CredentialKind, CredentialTarget, SecretStore, TempMailLocalAddress};
use mailbox_service::tempmail;
use mailbox_storage::{AppSecretStore, MailboxStore};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

const ADDRESS: &str = "fixture-temp@example.test";
const DESTINATION: &str = "receiver@example.test";
const JWT: &str = "fixture-user-token";
const ADMIN: &str = "fixture-admin-token";
type Calls = Arc<Mutex<Vec<&'static str>>>;

#[path = "b5c_temp_sync.rs"]
mod b5c_temp_sync;

async fn user_send(
    State(calls): State<Calls>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> (StatusCode, &'static str) {
    assert_eq!(headers["authorization"], format!("Bearer {JWT}"));
    assert_eq!(payload["to_mail"], DESTINATION);
    assert_eq!(payload["subject"], "(无主题)");
    assert_eq!(payload["content"], "Synthetic relay content");
    calls.lock().unwrap().push("user");
    (StatusCode::BAD_REQUEST, "No balance")
}

async fn admin_send(
    State(calls): State<Calls>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> Json<Value> {
    assert_eq!(headers["x-admin-auth"], ADMIN);
    assert_eq!(payload["from_mail"], ADDRESS);
    assert_eq!(payload["to_mail"], DESTINATION);
    assert_eq!(payload["subject"], "(无主题)");
    assert_eq!(payload["content"], "Synthetic relay content");
    calls.lock().unwrap().push("admin");
    Json(json!({"status":"ok", "saved":true}))
}

#[tokio::test]
async fn temp_mail_admin_fallback_after_definite_rejection_replays_the_saved_receipt() {
    let Some(paths) = isolated_profile(
        "b5c_temp_send::temp_mail_admin_fallback_after_definite_rejection_replays_the_saved_receipt",
    ) else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let calls = Calls::default();
    let app = Router::new()
        .route("/api/send_mail", post(user_send))
        .route("/admin/send_mail", post(admin_send))
        .with_state(calls.clone());
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = stopped.await;
            })
            .await
            .unwrap();
    });
    tempmail::tempmail_config_set(request(json!({
        "worker_domain": base, "email_domain":"example.test", "admin_password": ADMIN,
        "auto_grant_send":false
    })))
    .unwrap();
    let id = Uuid::new_v4();
    let store = MailboxStore::open_app_database(&paths).unwrap();
    store
        .upsert_temp_address(&TempMailLocalAddress {
            id,
            address: ADDRESS.to_owned(),
            domain: "example.test".to_owned(),
            remote_id: Some(123),
            label: None,
            created_epoch_secs: 100,
        })
        .unwrap();
    AppSecretStore
        .set_secret(
            &CredentialTarget::new(id, CredentialKind::TempEmailJwt),
            JWT,
        )
        .unwrap();
    let intent = Uuid::new_v4();
    let send = |check| {
        tempmail::temp_mail_send(request(json!({
            "temp_address_id":id, "send_intent_id":intent, "check_intent_only":check,
            "to_mail":format!(" {DESTINATION} "), "subject":" ", "is_html":false,
            "content":"Synthetic relay content"
        })))
    };
    let first = send(false).await.unwrap();
    assert_eq!(first.saved, Some(true));
    assert!(first.message.unwrap().contains("管理员代发成功"));
    for check in [true, false] {
        let reused = send(check).await.unwrap();
        assert_eq!(reused.status, "ok");
        assert_eq!(reused.saved, Some(true));
    }
    assert_eq!(*calls.lock().unwrap(), ["user", "admin"]);
    stop.send(()).unwrap();
    server.await.unwrap();
}

#[tokio::test]
async fn global_inbox_requires_https_and_admin_before_enabling_and_disabled_reads_stay_local() {
    let Some(paths) = isolated_profile(concat!(
        "b5c_temp_send::",
        "global_inbox_requires_https_and_admin_before_enabling_and_disabled_reads_stay_local"
    )) else {
        return;
    };
    let endpoint = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = endpoint.local_addr().unwrap();
    let settings = |protocol, admin: Option<&str>| {
        tempmail::tempmail_config_set(request(json!({
            "worker_domain":format!("{protocol}://{address}"), "email_domain":"example.test",
            "admin_password":admin, "auto_grant_send":false
        })))
        .unwrap()
    };
    let page = || tempmail::temp_mail_global_inbox_page(request(json!({"offset":0})));
    let expect_disabled = |result: tempmail::CommandResult<tempmail::GlobalInboxPage>| {
        assert!(matches!(result, Err(error) if error.code == "TEMPMAIL_GLOBAL_DISABLED"));
    };
    expect_disabled(page().await);
    settings("http", None);
    assert!(matches!(tempmail::temp_mail_global_inbox_set_enabled(true),
        Err(error) if error.code == "TEMPMAIL_GLOBAL_HTTPS_REQUIRED"
    ));
    settings("https", None);
    assert!(matches!(tempmail::temp_mail_global_inbox_set_enabled(true),
        Err(error) if error.code == "TEMPMAIL_ADMIN_PASSWORD_EMPTY"
    ));
    settings("https", Some(ADMIN));
    assert!(
        tempmail::temp_mail_global_inbox_set_enabled(true)
            .unwrap()
            .global_inbox_enabled
    );
    assert!(
        !tempmail::temp_mail_global_inbox_set_enabled(false)
            .unwrap()
            .global_inbox_enabled
    );
    expect_disabled(page().await);
    let detail = tempmail::temp_mail_global_inbox_detail(request(json!({"id":7,"offset":0}))).await;
    assert!(matches!(detail, Err(error) if error.code == "TEMPMAIL_GLOBAL_DISABLED"));
    let store = MailboxStore::open_app_database(&paths).unwrap();
    assert!(store.list_accounts().unwrap().is_empty());
    assert!(store.list_temp_addresses().unwrap().is_empty());
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(50), endpoint.accept())
            .await
            .is_err()
    );
}
