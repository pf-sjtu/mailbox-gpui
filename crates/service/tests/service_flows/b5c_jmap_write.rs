use super::TOKEN;
use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
};
use mailbox_backends::jmap::{JmapAuth, JmapClient, JmapConnectionConfig};
use mailbox_core::AppError;
use serde_json::{Value, json};
use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

async fn respond(
    State(calls): State<Arc<AtomicUsize>>,
    headers: HeaderMap,
    Json(packet): Json<Value>,
) -> Response {
    assert_eq!(headers["authorization"], format!("Bearer {TOKEN}"));
    let (method, target, tag) = {
        let calls = packet["methodCalls"].as_array().unwrap();
        assert_eq!(calls.len(), 1);
        let fields = calls[0].as_array().unwrap();
        (&fields[0], &fields[1], &fields[2])
    };
    assert_eq!(target["accountId"], "fixture-account");
    let (method, reply) = match calls.fetch_add(1, Ordering::AcqRel) {
        0 => {
            assert_eq!(method, "Email/set");
            assert_eq!(
                target["update"],
                json!({"email-17":{"keywords/project~1a~0b":true,"keywords/$seen":null}})
            );
            ("Email/set", json!({"updated":{"email-17":null}}))
        }
        1 => {
            assert_eq!(method, "Email/set");
            assert_eq!(
                target["update"],
                json!({"email-17":{"mailboxIds":{"archive":true}}})
            );
            (
                "Email/set",
                json!({"notUpdated":{"email-17":{"type":"forbidden"}}}),
            )
        }
        2 => {
            assert_eq!(method, "Email/set");
            assert_eq!(
                target["update"],
                json!({"email-17":{"mailboxIds":{"archive":true}}})
            );
            ("Email/set", json!({"updated":{"email-17":null}}))
        }
        3 => {
            assert_eq!(method, "EmailSubmission/set");
            assert_eq!(
                target["create"],
                json!({"submission":{"identityId":"sender", "emailId":"email-17"}})
            );
            let using = packet["using"].as_array().unwrap();
            let code = if using
                .iter()
                .any(|capability| capability == "urn:ietf:params:jmap:submission")
            {
                "accountNotSupportedByMethod"
            } else {
                "unknownCapability"
            };
            ("error", json!({"type":code}))
        }
        4 => {
            assert_eq!(method, "Email/set");
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        step => panic!("unexpected JMAP write {step}: {packet}"),
    };
    Json(json!({"methodResponses":[[method, reply, tag]]})).into_response()
}

#[tokio::test]
async fn jmap_writes_send_exact_patch_and_expose_object_and_http_failures() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let api_url = format!("http://{}/jmap", listener.local_addr().unwrap());
    let calls = Arc::new(AtomicUsize::new(0));
    let app = Router::new()
        .route("/jmap", post(respond))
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
    let client = JmapClient::new(JmapConnectionConfig {
        account_id: uuid::Uuid::new_v4(),
        api_url,
        jmap_account_id: "fixture-account".to_owned(),
        timeout: Duration::from_secs(4),
    })
    .unwrap();
    let auth = JmapAuth {
        access_token: TOKEN,
    };
    client
        .set_email_keywords(&auth, "email-17", &["project/a~b"], &["$seen"])
        .await
        .unwrap();
    let rejected = client
        .move_email(&auth, "email-17", "archive")
        .await
        .unwrap_err();
    assert!(
        rejected
            .to_string()
            .contains("notUpdated email-17: forbidden")
    );
    client
        .move_email(&auth, "email-17", "archive")
        .await
        .unwrap();
    let rejected = client
        .submit_email(&auth, "sender", "email-17")
        .await
        .unwrap_err();
    assert!(rejected.to_string().contains("accountNotSupportedByMethod"));
    assert!(matches!(
        client.move_email(&auth, "email-17", "archive").await,
        Err(AppError::Network { code, retryable: true, .. }) if code == "JMAP_HTTP_STATUS_FAILED"
    ));
    assert_eq!(calls.load(Ordering::Acquire), 5);
    stop.send(()).unwrap();
    server.await.unwrap();
}
