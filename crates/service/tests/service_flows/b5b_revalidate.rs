use super::{account, isolated_profile, request};
use axum::{
    Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use mailbox_core::{
    AccountServerConfig, AccountStatus, CredentialKind, CredentialTarget, MailServerPreset,
    ProtocolKind, SecretStore, SocketSecurity, SpecialUse,
};
use mailbox_service::sync_commands;
use mailbox_storage::{AppSecretStore, MailboxStore};
use serde_json::json;
use std::sync::{Arc, Mutex};

const EMAIL: &str = "revalidate@example.test";
const PASSWORD: &str = "synthetic-revalidation";
const FIND_FOLDER: &str = concat!(
    r#"<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/""#,
    r#" xmlns:m="http://schemas.microsoft.com/exchange/services/2006/messages""#,
    r#" xmlns:t="http://schemas.microsoft.com/exchange/services/2006/types">"#,
    "<s:Body><m:FindFolderResponse><m:ResponseMessages>",
    r#"<m:FindFolderResponseMessage ResponseClass="Success"><m:ResponseCode>NoError</m:ResponseCode>"#,
    r#"<m:RootFolder TotalItemsInView="0" IncludesLastItemInRange="true"><t:Folders/></m:RootFolder>"#,
    "</m:FindFolderResponseMessage></m:ResponseMessages></m:FindFolderResponse></s:Body></s:Envelope>",
);

#[derive(Default)]
struct Probe {
    calls: Vec<StatusCode>,
    fail_temporarily: bool,
}

async fn response(
    State(probe): State<Arc<Mutex<Probe>>>,
    headers: HeaderMap,
    xml: String,
) -> Response {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    assert!(xml.contains("<m:FindFolder"));
    let expected = STANDARD.encode(format!("{EMAIL}:{PASSWORD}"));
    let mut probe = probe.lock().unwrap();
    let status = if headers[header::AUTHORIZATION] != format!("Basic {expected}") {
        StatusCode::UNAUTHORIZED
    } else if probe.fail_temporarily {
        StatusCode::SERVICE_UNAVAILABLE
    } else {
        StatusCode::OK
    };
    probe.calls.push(status);
    if status != StatusCode::OK {
        return status.into_response();
    }
    (
        [(header::CONTENT_TYPE, "text/xml; charset=utf-8")],
        FIND_FOLDER,
    )
        .into_response()
}

#[tokio::test]
async fn exchange_revalidation_recovers_after_auth_and_preserves_status_on_transient_error() {
    let Some(paths) = isolated_profile(concat!(
        "b5b_revalidate::",
        "exchange_revalidation_recovers_after_auth_and_preserves_status_on_transient_error"
    )) else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, EMAIL, ProtocolKind::Exchange);
    let endpoint = MailServerPreset {
        host: format!("http://{address}"),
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
            auth_hint: "password".to_owned(),
            incoming_username: None,
            outgoing_username: None,
        })
        .unwrap();
    let probe = Arc::new(Mutex::new(Probe::default()));
    let router = Router::new()
        .route("/EWS/Exchange.asmx", post(response))
        .with_state(probe.clone());
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        axum::serve(listener, router)
            .with_graceful_shutdown(async {
                let _ = stopped.await;
            })
            .await
            .unwrap();
    });
    let target = CredentialTarget::new(owner.id, CredentialKind::ImapPassword);
    let revalidate = || sync_commands::account_revalidate(request(json!({"account_id": owner.id})));
    let status = || store.account_by_id(owner.id).unwrap().unwrap().status;

    AppSecretStore
        .set_secret(&target, "rejected-fixture-password")
        .unwrap();
    let rejected = revalidate().await.unwrap();
    assert!(!rejected.imap_ok);
    assert_eq!(status(), AccountStatus::NeedsAuth);

    AppSecretStore.set_secret(&target, PASSWORD).unwrap();
    let recovered = revalidate().await.unwrap();
    assert!(recovered.imap_ok);
    assert_eq!(status(), AccountStatus::Active);
    assert!(
        store
            .list_folders(owner.id)
            .unwrap()
            .iter()
            .any(|folder| { folder.special_use == Some(SpecialUse::Inbox) })
    );

    probe.lock().unwrap().fail_temporarily = true;
    let transient = revalidate().await.unwrap();
    assert!(!transient.imap_ok);
    assert!(transient.error.is_some());
    assert_eq!(status(), AccountStatus::Active);
    assert_eq!(
        probe.lock().unwrap().calls,
        [
            StatusCode::UNAUTHORIZED,
            StatusCode::OK,
            StatusCode::SERVICE_UNAVAILABLE
        ]
    );
    stop.send(()).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap();
}
