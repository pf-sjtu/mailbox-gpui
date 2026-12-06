use axum::{
    Router,
    body::to_bytes,
    extract::{Request, State},
    http::{Method, StatusCode},
    response::{IntoResponse, Response},
};
use mailbox_backends::graph::{GraphAuth, GraphClient, GraphConnectionConfig, graph_message_id};
use mailbox_core::{AppError, SpecialUse};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

const ACCESS: GraphAuth<'static> = GraphAuth {
    access_token: "graph-loopback",
};
type Calls = Arc<Mutex<Vec<(Method, String)>>>;

async fn handle(State(calls): State<Calls>, request: Request) -> Response {
    assert_eq!(request.headers()["authorization"], "Bearer graph-loopback");
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let query = request.uri().query().unwrap_or_default().to_owned();
    calls.lock().unwrap().push((method.clone(), path.clone()));
    match (method, path.as_str()) {
        (Method::GET, "/v1.0/me/mailFolders") => {
            assert_eq!(query, "$top=200");
            axum::Json(json!({"value":[{"id":"inbox","displayName":"Fixture inbox"}]}))
                .into_response()
        }
        (Method::GET, "/v1.0/me/mailFolders/inbox/messages") => {
            assert!(query.contains("$top=2&$skip=3"));
            assert!(query.contains("$orderby=receivedDateTime%20desc"));
            axum::Json(json!({"value":[{
                "id":"message-42", "subject":"Fixture Graph message", "isRead":false,
                "flag":{"flagStatus":"flagged"}, "hasAttachments":true,
                "receivedDateTime":"2026-12-05T10:00:00Z",
                "from":{"emailAddress":{"address":"sender@example.test"}}
            }]}))
            .into_response()
        }
        (Method::GET, "/v1.0/me/messages/message-42") => {
            assert_eq!(query, "$select=body");
            axum::Json(json!({"body":{"content":"Fixture body"}})).into_response()
        }
        (Method::PATCH, "/v1.0/me/messages/message-42") => {
            assert_eq!(
                json_body(request).await,
                json!({"isRead":true,"flag":{"flagStatus":"notFlagged"}})
            );
            StatusCode::NO_CONTENT.into_response()
        }
        (Method::POST, "/v1.0/me/messages/message-42/move") => {
            assert_eq!(json_body(request).await, json!({"destinationId":"archive"}));
            axum::Json(json!({"id":"moved-42"})).into_response()
        }
        (Method::POST, "/v1.0/me/sendMail") => {
            assert_eq!(
                json_body(request).await,
                json!({"message":{"subject":"Fixture out"}, "saveToSentItems":true})
            );
            StatusCode::ACCEPTED.into_response()
        }
        (Method::PATCH, "/v1.0/me/messages/unavailable") => {
            StatusCode::SERVICE_UNAVAILABLE.into_response()
        }
        (Method::PATCH, "/v1.0/me/messages/missing") => StatusCode::NOT_FOUND.into_response(),
        (Method::PATCH, "/v1.0/me/messages/rejected") => StatusCode::FORBIDDEN.into_response(),
        (other, path) => panic!("unexpected Graph request {other} {path}"),
    }
}

async fn json_body(request: Request) -> Value {
    assert_eq!(request.headers()["content-type"], "application/json");
    serde_json::from_slice(&to_bytes(request.into_body(), 8192).await.unwrap()).unwrap()
}

async fn serve() -> (
    GraphClient,
    Uuid,
    Calls,
    tokio::sync::oneshot::Sender<()>,
    tokio::task::JoinHandle<()>,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let account_id = Uuid::new_v4();
    let config = GraphConnectionConfig {
        account_id,
        base_url: format!("http://{}/v1.0/", listener.local_addr().unwrap()),
    };
    let client = GraphClient::with_config(config).unwrap();
    let calls = Calls::default();
    let router = Router::new().fallback(handle).with_state(calls.clone());
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        axum::serve(listener, router)
            .with_graceful_shutdown(async {
                let _ = stopped.await;
            })
            .await
            .unwrap();
    });
    (client, account_id, calls, stop, server)
}

#[tokio::test]
async fn graph_backend_translates_wire_operations_and_accepts_successful_empty_replies() {
    let (client, account_id, calls, stop, server) = serve().await;
    let folders = client.list_folders(ACCESS).await.unwrap();
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0].special_use, Some(SpecialUse::Inbox));
    let messages = client.list_messages(ACCESS, "inbox", 2, 3).await.unwrap();
    assert_eq!(messages.len(), 1);
    let mail = &messages[0];
    assert_eq!(mail.id, graph_message_id(account_id, "message-42"));
    assert_eq!(mail.folder_id, folders[0].id);
    assert!(mail.flagged && mail.has_attachment && !mail.seen);
    assert_eq!(
        client.fetch_body(ACCESS, "message-42").await.unwrap(),
        "Fixture body"
    );
    client
        .update_flags(ACCESS, "message-42", Some(true), Some(false))
        .await
        .unwrap();
    client
        .move_message(ACCESS, "message-42", "archive")
        .await
        .unwrap();
    client
        .send_mail(ACCESS, &json!({"subject":"Fixture out"}))
        .await
        .unwrap();
    assert_eq!(calls.lock().unwrap().len(), 6);
    stop.send(()).unwrap();
    server.await.unwrap();
}

#[tokio::test]
async fn graph_write_never_accepts_empty_http_error_responses() {
    let (client, _, calls, stop, server) = serve().await;
    for (id, retryable) in [("unavailable", true), ("missing", false)] {
        let outcome = client.update_flags(ACCESS, id, Some(true), None).await;
        assert!(
            matches!(outcome,
                Err(AppError::Network { code, retryable: actual, .. })
                if code == "GRAPH_HTTP_STATUS_FAILED" && actual == retryable
            ),
            "HTTP error for {id} was not returned"
        );
    }
    let forbidden = client
        .update_flags(ACCESS, "rejected", Some(true), None)
        .await;
    assert!(
        matches!(forbidden, Err(AppError::Auth { code, retryable: false, .. }) if code == "GRAPH_AUTH_FAILED")
    );
    assert_eq!(calls.lock().unwrap().len(), 3);
    stop.send(()).unwrap();
    server.await.unwrap();
}
