use super::{Duration, EwsAuth, EwsClient, EwsConnectionConfig, MailboxStore, sync_folder_pages};
use axum::{Router, extract::State, http::HeaderMap, routing::post};
use mailbox_core::{AppPaths, ProtocolKind, SpecialUse};
use mailbox_storage::DbService;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

const KIND: &str = "ews-items";
const FIRST: &str = r#"<t:Message><t:ItemId Id="first"/><t:Subject>First page</t:Subject><t:IsRead>false</t:IsRead></t:Message>"#;
const SECOND: &str = r#"<t:Message><t:ItemId Id="second"/><t:Subject>Find fallback</t:Subject><t:IsRead>true</t:IsRead></t:Message>"#;

struct Page {
    request_contains: &'static str,
    request_omits: Option<&'static str>,
    response: String,
}

type Script = Arc<Mutex<VecDeque<Page>>>;

fn delta(state: &str, complete: bool, changes: &str) -> String {
    format!(
        "<m:SyncFolderItemsResponseMessage><m:ResponseCode>NoError</m:ResponseCode><m:SyncState>{state}</m:SyncState><m:IncludesLastItemInRange>{complete}</m:IncludesLastItemInRange><m:Changes>{changes}</m:Changes></m:SyncFolderItemsResponseMessage>"
    )
}

fn error(code: &str) -> String {
    format!("<m:ResponseCode>{code}</m:ResponseCode>")
}

async fn serve(State(script): State<Script>, headers: HeaderMap, request: String) -> String {
    assert_eq!(headers["authorization"], "Bearer fixture-paging-token");
    let page = script.lock().unwrap().pop_front().expect("额外 EWS 请求");
    assert!(request.contains(page.request_contains), "{request}");
    if let Some(unexpected) = page.request_omits {
        assert!(!request.contains(unexpected), "{request}");
    }
    format!(
        r#"<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" xmlns:m="http://schemas.microsoft.com/exchange/services/2006/messages" xmlns:t="http://schemas.microsoft.com/exchange/services/2006/types"><s:Body>{}</s:Body></s:Envelope>"#,
        page.response
    )
}

fn pages() -> VecDeque<Page> {
    VecDeque::from([
        Page {
            request_contains: "<m:SyncState>expired</m:SyncState>",
            request_omits: None,
            response: error("ErrorInvalidSyncStateData"),
        },
        Page {
            request_contains: r#"<t:DistinguishedFolderId Id="inbox"/>"#,
            request_omits: Some("<m:SyncState>"),
            response: delta("page-one", false, &format!("<t:Create>{FIRST}</t:Create>")),
        },
        Page {
            request_contains: "<m:SyncState>page-one</m:SyncState>",
            request_omits: None,
            response: delta("page-one", false, ""),
        },
        Page {
            request_contains: "<m:SyncState>page-one</m:SyncState>",
            request_omits: None,
            response: delta(
                "recovered",
                true,
                r#"<t:ReadFlagChange><t:ItemId Id="first"/><t:IsRead>true</t:IsRead></t:ReadFlagChange>"#,
            ),
        },
        Page {
            request_contains: "<m:SyncState>recovered</m:SyncState>",
            request_omits: None,
            response: error("ErrorNotSupported"),
        },
        Page {
            request_contains: "<m:FindItem",
            request_omits: Some("<m:SyncFolderItems"),
            response: format!(
                "<m:ResponseCode>NoError</m:ResponseCode><m:RootFolder><t:Items>{SECOND}</t:Items></m:RootFolder>"
            ),
        },
        Page {
            request_contains: "<m:FindItem",
            request_omits: Some("<m:SyncFolderItems"),
            response: format!(
                "<m:ResponseCode>NoError</m:ResponseCode><m:RootFolder><t:Items>{SECOND}</t:Items></m:RootFolder>"
            ),
        },
    ])
}

#[tokio::test]
async fn b5c_ews_restarts_expired_paging_preserves_cursor_and_falls_back_to_find() {
    let script = Arc::new(Mutex::new(pages()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!(
        "http://{}/EWS/Exchange.asmx",
        listener.local_addr().unwrap()
    );
    let router = Router::new()
        .route("/EWS/Exchange.asmx", post(serve))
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
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let client = EwsClient::new(EwsConnectionConfig::new(endpoint), http);
    let auth = EwsAuth::Bearer {
        access_token: "fixture-paging-token".to_owned(),
    };
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(dir.path());
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let db = DbService::open_app(&paths).unwrap();
    let mut owner = crate::tests::account_for_test("ews-paging@example.test");
    owner.protocol = ProtocolKind::Exchange;
    let inbox = crate::tests::folder_for_test(owner.id, "inbox", SpecialUse::Inbox);
    store.insert_account(&owner).unwrap();
    store.insert_folder(&inbox).unwrap();
    store
        .set_protocol_folder_sync_state(
            owner.id,
            inbox.id,
            KIND,
            &json!({"Delta":{"state":"expired","initialized":true}}).to_string(),
        )
        .unwrap();
    let sync = || sync_folder_pages(&db, &client, &auth, &inbox, false, Duration::from_secs(4));
    let cursor = || {
        let state = store
            .protocol_folder_sync_state(owner.id, inbox.id, KIND)
            .unwrap()
            .unwrap();
        serde_json::from_str::<Value>(&state).unwrap()
    };
    let interrupted = sync().await;
    assert_eq!(interrupted.inserted, 1);
    assert!(interrupted.error.unwrap().contains("没有推进同步状态"));
    assert_eq!(
        cursor(),
        json!({"Delta":{"state":"page-one","initialized":false}})
    );
    let first = MailboxStore::initial_ews_message_id(owner.id, "first");
    assert!(!store.message_envelope(first).unwrap().seen);

    let resumed = sync().await;
    assert!(resumed.error.is_none());
    assert!(store.message_envelope(first).unwrap().seen);
    assert_eq!(
        cursor(),
        json!({"Delta":{"state":"recovered","initialized":true}})
    );

    let fallback = sync().await;
    assert!(fallback.error.is_none());
    assert_eq!(fallback.inserted, 1);
    assert_eq!(cursor(), json!({"Find":{"offset":0}}));
    let again = sync().await;
    assert!(again.error.is_none());
    assert_eq!(again.inserted, 0);
    assert_eq!(again.skipped_existing, 1);
    assert_eq!(
        store
            .list_message_envelopes_by_folder(inbox.id, 5, 0)
            .unwrap()
            .len(),
        2
    );
    assert!(script.lock().unwrap().is_empty());
    stop.send(()).unwrap();
    server.await.unwrap();
}
