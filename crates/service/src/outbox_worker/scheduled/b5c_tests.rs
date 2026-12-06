use super::*;
use axum::{
    Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use mailbox_core::{
    AccountServerConfig, AccountStatus, MailServerPreset, ScheduledSendStatus, SocketSecurity,
    SpecialUse,
};
use serde_json::json;

const EMAIL: &str = "scheduled-fixture@example.test";
const PASSWORD: &str = "scheduled-loopback";
type Deliveries = Arc<Mutex<Vec<Vec<u8>>>>;

async fn receive(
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
    assert!(xml.contains("<m:SavedItemFolderId><t:DistinguishedFolderId Id=\"sentitems\"/>"));
    let (_, encoded) = xml
        .split_once("<t:MimeContent CharacterSet=\"UTF-8\">")
        .unwrap();
    let (encoded, _) = encoded.split_once("</t:MimeContent>").unwrap();
    deliveries
        .lock()
        .unwrap()
        .push(STANDARD.decode(encoded).unwrap());
    concat!(
        "<m:CreateItemResponse xmlns:m=\"http://schemas.microsoft.com/exchange/services/2006/messages\">",
        "<m:ResponseMessages><m:CreateItemResponseMessage ResponseClass=\"Success\">",
        "<m:ResponseCode>NoError</m:ResponseCode></m:CreateItemResponseMessage>",
        "</m:ResponseMessages></m:CreateItemResponse>"
    ).into_response()
}

fn seed_account(paths: &AppPaths, endpoint: std::net::SocketAddr) -> (MailboxStore, Account) {
    AppConfig::default().save_to_paths(paths).unwrap();
    let store = MailboxStore::open_app_database(paths).unwrap();
    let mut owner = crate::tests::account_for_test(EMAIL);
    owner.protocol = ProtocolKind::Exchange;
    store.insert_account(&owner).unwrap();
    store
        .insert_identity(&mailbox_core::Identity {
            id: Uuid::new_v4(),
            account_id: owner.id,
            display_name: "Fixture".to_owned(),
            reply_to: None,
            signature_id: None,
            is_default: true,
        })
        .unwrap();
    for (name, role) in [("Drafts", SpecialUse::Drafts), ("Sent", SpecialUse::Sent)] {
        store
            .insert_folder(&crate::tests::folder_for_test(owner.id, name, role))
            .unwrap();
    }
    let preset = MailServerPreset {
        host: format!("http://{endpoint}"),
        port: endpoint.port(),
        security: SocketSecurity::Ssl,
    };
    store
        .upsert_account_server_config(&AccountServerConfig {
            account_id: owner.id,
            source: "manual".to_owned(),
            domain: "example.test".to_owned(),
            incoming: preset.clone(),
            outgoing: preset,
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

#[tokio::test]
async fn b5c_scheduled_ews_delivery_persists_one_receipt_and_rechecks_account_before_sending() {
    let Some(paths) = crate::tests::profile::isolated_profile(concat!(
        "outbox_worker::scheduled::b5c_tests::",
        "b5c_scheduled_ews_delivery_persists_one_receipt_and_rechecks_account_before_sending"
    )) else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (store, owner) = seed_account(&paths, listener.local_addr().unwrap());
    let deliveries = Deliveries::default();
    let router = Router::new()
        .route("/EWS/Exchange.asmx", post(receive))
        .with_state(deliveries.clone());
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        axum::serve(listener, router)
            .with_graceful_shutdown(async {
                let _ = stopped.await;
            })
            .await
            .unwrap();
    });
    let now = current_outbox_epoch_secs();
    let schedule =
        |subject, at| {
            crate::message::compose_schedule(serde_json::from_value(json!({
            "account_id":owner.id, "apply_signature":false,
            "to":[{"address":"receiver@example.test"}], "subject":subject,
            "text_body":"Frozen scheduled body", "attachments":[], "scheduled_at_epoch_secs":at,
        })).unwrap()).unwrap()
        };
    let first = schedule("First scheduled fixture", now + 3600);
    let next = schedule("Later scheduled fixture", now + 7200);
    let first_id = Uuid::parse_str(&first.scheduled_send_id).unwrap();
    let next_id = Uuid::parse_str(&next.scheduled_send_id).unwrap();
    let run = |time| {
        let paths = paths.clone();
        tokio::task::spawn_blocking(move || {
            let store = MailboxStore::open_app_database(&paths).unwrap();
            let config = AppConfig::load_from_paths(&paths).unwrap();
            crate::message::dispatch_due_scheduled_sends(
                &store,
                &paths,
                &config,
                time,
                |account, draft, message_id| {
                    smtp_send_for_account_blocking(account.id, draft.clone(), message_id)
                },
            )
            .unwrap()
        })
    };

    assert_eq!(run(now + 3601).await.unwrap(), 1);
    assert!(
        matches!(store.scheduled_send(first_id), Err(AppError::NotFound { code, .. }) if code == "SCHEDULED_SEND_NOT_FOUND")
    );
    let first_draft = Uuid::parse_str(&first.draft_message_id).unwrap();
    assert!(store.message_envelope(first_draft).is_err());
    assert_eq!(
        store.scheduled_send(next_id).unwrap().status,
        ScheduledSendStatus::Pending
    );
    assert_eq!(run(now + 3602).await.unwrap(), 0);

    store
        .update_account_status(owner.id, AccountStatus::NeedsAuth)
        .unwrap();
    assert_eq!(run(now + 7201).await.unwrap(), 0);
    let failed = store.scheduled_send(next_id).unwrap();
    assert_eq!(failed.status, ScheduledSendStatus::Failed);
    assert!(failed.last_error.unwrap().contains("preflight rejected"));
    assert!(failed.remote_message_id.is_none());
    {
        let deliveries = deliveries.lock().unwrap();
        assert_eq!(deliveries.len(), 1);
        let parsed = mail_parser::MessageParser::default()
            .parse(&deliveries[0])
            .unwrap();
        assert_eq!(parsed.subject(), Some("First scheduled fixture"));
        assert!(parsed.message_id().is_some());
        assert_eq!(parsed.body_text(0).unwrap().trim(), "Frozen scheduled body");
    }
    stop.send(()).unwrap();
    server.await.unwrap();
}
