use super::{account, folder, isolated_profile, message, request};
use axum::{
    Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use mailbox_core::{
    Account, AccountServerConfig, AppConfig, AppPaths, CredentialKind, CredentialTarget,
    MailServerPreset, ProtocolKind, SecretStore, SocketSecurity, SpecialUse, SyncPreferences,
};
use mailbox_service::{platform::AppHost, rules, sync_commands};
use mailbox_storage::{AppSecretStore, BlobStore, MailboxStore};
use serde_json::json;
use std::sync::{Arc, Mutex};

#[path = "b5c_direct_send.rs"]
mod b5c_direct_send;

const FORWARD_TO: &str = "archive@example.test";
const EMAIL: &str = "relay@example.test";
const PASSWORD: &str = "relay-fixture";

fn setup(paths: &AppPaths, address: std::net::SocketAddr, source: &str) -> (MailboxStore, Account) {
    AppConfig {
        sync: Some(SyncPreferences {
            auto_sync_enabled: false,
            ..SyncPreferences::default()
        }),
        ..AppConfig::default()
    }
    .save_to_paths(paths)
    .unwrap();
    let store = MailboxStore::open_app_database(paths).unwrap();
    let owner = account(&store, EMAIL, ProtocolKind::Exchange);
    let server = MailServerPreset {
        host: format!("http://{address}"),
        port: address.port(),
        security: SocketSecurity::Ssl,
    };
    store
        .upsert_account_server_config(&AccountServerConfig {
            account_id: owner.id,
            source: source.to_owned(),
            domain: "example.test".to_owned(),
            incoming: server.clone(),
            outgoing: server,
            auth_hint: "fixture".to_owned(),
            incoming_username: None,
            outgoing_username: None,
        })
        .unwrap();
    AppSecretStore
        .set_secret(
            &CredentialTarget::new(owner.id, CredentialKind::ImapPassword),
            PASSWORD,
        )
        .unwrap();
    (store, owner)
}

type Deliveries = Arc<Mutex<Vec<Vec<u8>>>>;

async fn deliver(
    State(deliveries): State<Deliveries>,
    headers: HeaderMap,
    xml: String,
) -> Response {
    if headers["authorization"]
        .to_str()
        .unwrap()
        .starts_with("NTLM ")
    {
        assert!(xml.is_empty());
        return (
            StatusCode::UNAUTHORIZED,
            [(header::WWW_AUTHENTICATE, "Basic realm=\"fixture\"")],
        )
            .into_response();
    }
    let basic = STANDARD.encode(format!("{EMAIL}:{PASSWORD}"));
    assert_eq!(headers["authorization"], format!("Basic {basic}"));
    assert!(xml.contains("CreateItem MessageDisposition=\"SendAndSaveCopy\""));
    let (_, mime) = xml
        .split_once("<t:MimeContent CharacterSet=\"UTF-8\">")
        .unwrap();
    let (mime, _) = mime.split_once("</t:MimeContent>").unwrap();
    deliveries
        .lock()
        .unwrap()
        .push(STANDARD.decode(mime).unwrap());
    concat!(
        "<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" ",
        "xmlns:m=\"http://schemas.microsoft.com/exchange/services/2006/messages\"><s:Body>",
        "<m:CreateItemResponse><m:ResponseMessages><m:CreateItemResponseMessage ResponseClass=\"Success\">",
        "<m:ResponseCode>NoError</m:ResponseCode></m:CreateItemResponseMessage></m:ResponseMessages>",
        "</m:CreateItemResponse></s:Body></s:Envelope>"
    ).into_response()
}

#[tokio::test]
async fn rule_relay_delivers_mime_once_and_blocks_automatic_mail_and_forward_loops() {
    let Some(paths) = isolated_profile(
        "b5c_rules::rule_relay_delivers_mime_once_and_blocks_automatic_mail_and_forward_loops",
    ) else {
        return;
    };
    let bind = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (store, owner) = setup(&paths, bind.local_addr().unwrap(), "manual");
    let deliveries = Deliveries::default();
    let router = Router::new()
        .route("/EWS/Exchange.asmx", post(deliver))
        .with_state(deliveries.clone());
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        axum::serve(bind, router)
            .with_graceful_shutdown(async {
                let _ = stopped.await;
            })
            .await
            .unwrap();
    });
    let inbox = folder(&store, &owner, "ews:fixture", Some(SpecialUse::Inbox), None);
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    let seed = |subject: &str, headers: &str, original_id: Option<&str>| {
        let id = message(&store, &inbox, subject, 100);
        let message_id_header = original_id.map_or_else(String::new, |original_id| {
            let mut envelope = store.message_envelope(id).unwrap();
            store.delete_message(id).unwrap();
            envelope.rfc_message_id = Some(original_id.to_owned());
            store.insert_message_envelope(&envelope).unwrap();
            format!("Message-ID: {original_id}\r\n")
        });
        let mime = format!(
            "From: sender@example.test\r\nTo: {EMAIL}\r\nSubject: {subject}\r\n{message_id_header}{headers}\r\nFixture relay body\r\n"
        );
        let reference = blobs.put_message_body(id, mime.as_bytes()).unwrap();
        store.set_message_body_ref(id, &reference).unwrap();
        id
    };
    let source = Some("<rule-relay-original@example.test>");
    let normal = seed("Forward fixture", "", source);
    let duplicate = seed("Forward fixture", "", source);
    assert_ne!(normal, duplicate);
    let automatic = seed(
        "Automatic fixture",
        "Auto-Submitted: auto-generated\r\n",
        None,
    );
    let looped = seed("Loop fixture", "X-Mailbox-Forwarded: 1\r\n", None);
    let forward = |message_id| {
        rules::rule_forward_send(request(json!({
            "account_id": owner.id, "message_id": message_id, "target": FORWARD_TO, "max_hops": 1
        })))
    };
    let first = forward(normal).await.unwrap();
    assert!(first.sent);
    assert!(
        store
            .rule_action_already_applied(normal, "forward", FORWARD_TO)
            .unwrap()
    );
    for (id, reason) in [
        (normal, "AlreadyForwarded"),
        (duplicate, "AlreadyForwarded"),
        (automatic, "SkippedSystemMail"),
        (looped, "BlockedHopLimit"),
    ] {
        let result = forward(id).await.unwrap();
        assert!(!result.sent, "{id} sent unexpectedly; expected {reason}");
        assert_eq!(result.reason, reason);
    }
    let vacation = rules::vacation_reply_send(request(json!({
        "account_id": owner.id, "message_id": automatic, "vacation_body": "away",
        "active": true, "now_epoch_secs": 100
    })))
    .await
    .unwrap();
    assert!(!vacation.sent);
    assert_eq!(vacation.reason, "SkippedSystemMail");
    let send_vacation = |now| {
        rules::vacation_reply_send(request(json!({
            "account_id": owner.id, "message_id": normal, "vacation_body": "Away fixture",
            "active": true, "now_epoch_secs": now, "dedup_window_secs": 300
        })))
    };
    assert!(send_vacation(100).await.unwrap().sent);
    let repeated = send_vacation(101).await.unwrap();
    assert!(!repeated.sent);
    assert_eq!(repeated.reason, "AlreadyReplied");
    assert_deliveries(&deliveries.lock().unwrap());
    stop.send(()).unwrap();
    server.await.unwrap();
}

fn assert_deliveries(deliveries: &[Vec<u8>]) {
    assert_eq!(deliveries.len(), 2);
    let parser = mail_parser::MessageParser::default();
    let parsed = parser.parse(&deliveries[0]).unwrap();
    assert!(parsed.subject().unwrap().contains("Forward fixture"));
    assert_eq!(
        parsed.to().unwrap().first().unwrap().address(),
        Some(FORWARD_TO)
    );
    let raw = String::from_utf8_lossy(&deliveries[0]);
    assert!(raw.contains("X-Mailbox-Forwarded:"));
    assert!(raw.contains("Fixture relay body"));
    let reply = parser.parse(&deliveries[1]).unwrap();
    assert_eq!(
        reply.to().unwrap().first().unwrap().address(),
        Some("sender@example.test")
    );
    assert!(reply.body_text(0).unwrap().contains("Away fixture"));
}

#[tokio::test]
async fn graph_sync_returns_unsupported_before_opening_any_protocol_connection() {
    let Some(paths) = isolated_profile(
        "b5c_rules::graph_sync_returns_unsupported_before_opening_any_protocol_connection",
    ) else {
        return;
    };
    let bind = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (store, owner) = setup(&paths, bind.local_addr().unwrap(), "graph");
    mailbox_service::start_services(AppHost::headless(), true);
    let result = sync_commands::account_sync_now(request(json!({"account_id": owner.id})))
        .await
        .unwrap_err();
    assert!(
        result.contains("PROTOCOL_NOT_IMPLEMENTED") && result.contains("Graph"),
        "{result}"
    );
    assert!(store.list_folders(owner.id).unwrap().is_empty());
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(50), bind.accept())
            .await
            .is_err()
    );
    mailbox_service::shutdown_services();
}
