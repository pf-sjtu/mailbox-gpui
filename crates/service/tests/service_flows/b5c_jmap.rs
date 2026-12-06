use super::{TOKEN, configure_account};
use crate::{isolated_profile, request};
use axum::{Json, Router, extract::State, http::HeaderMap, routing::post};
use mailbox_service::{platform::AppHost, sync_commands};
use mailbox_storage::BlobStore;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Remote {
    restarted: bool,
    calls: Vec<(String, Value)>,
}

type Fixture = Arc<Mutex<Remote>>;

async fn respond(
    State(fixture): State<Fixture>,
    headers: HeaderMap,
    Json(request): Json<Value>,
) -> Json<Value> {
    assert_eq!(headers["authorization"], format!("Bearer {TOKEN}"));
    let call = &request["methodCalls"][0];
    assert_eq!(call[1]["accountId"], "fixture-account");
    let tag = call[2].as_str().unwrap();
    let refreshed = {
        let mut remote = fixture.lock().unwrap();
        remote.calls.push((tag.to_owned(), call[1].clone()));
        remote.restarted
    };
    let state = if refreshed { "new-state" } else { "old-state" };
    let data =
        match tag {
            "mailboxes" => json!({"list":[
                {"id":"inbox","name":"Inbox","role":"inbox"},
                {"id":"archive","name":"Archive","role":"archive"}
            ]}),
            "email-state" => json!({"state":state}),
            "email-query" if call[1]["position"] == 0 => {
                let second = if refreshed { "added" } else { "stale" };
                json!({"queryState":state,"ids":["kept",second]})
            }
            "email-query" => {
                assert_eq!(call[1]["position"], 2);
                json!({"queryState":state,"ids":[]})
            }
            "email-get" => {
                let rows: Vec<_> = call[1]["ids"].as_array().unwrap().iter().map(|id| {
                let moved = refreshed && id == "kept";
                let mailbox = if moved { "archive" } else { "inbox" };
                let keywords = if moved { json!({"$seen":true}) } else { json!({}) };
                json!({"id":id,"subject":id,"mailboxIds":{(mailbox):true},"keywords":keywords})
            }).collect();
                json!({"list":rows})
            }
            "email-changes" if refreshed && call[1]["sinceState"] == "old-state" => {
                return Json(
                    json!({"methodResponses":[["error", {"type":"cannotCalculateChanges"}, tag]]}),
                );
            }
            "email-changes" => {
                assert_eq!(call[1]["sinceState"], state);
                json!({"newState":state,"created":[],"updated":[],"destroyed":[]})
            }
            unexpected => panic!("unexpected JMAP call {unexpected}"),
        };
    Json(json!({"methodResponses":[[call[0],data,tag]]}))
}

#[tokio::test]
async fn expired_jmap_state_rebuilds_without_replacing_kept_mail_or_leaving_stale_cache() {
    let Some(paths) = isolated_profile(concat!(
        "b5b_jmap::b5c_jmap::",
        "expired_jmap_state_rebuilds_without_replacing_kept_mail_or_leaving_stale_cache"
    )) else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (store, owner) = configure_account(&paths, listener.local_addr().unwrap());
    let fixture = Fixture::default();
    let app = Router::new()
        .route("/api", post(respond))
        .with_state(fixture.clone());
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = stopped.await;
            })
            .await
            .unwrap();
    });
    mailbox_service::start_services(AppHost::headless(), true);
    let sync = || sync_commands::account_sync_now(request(json!({"account_id":owner.id})));
    assert_eq!(sync().await.unwrap().total_inserted, 2);
    let id = |remote| mailbox_backends::jmap::jmap_message_id(owner.id, remote);
    let kept = id("kept");
    let stale = id("stale");
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    let mime = b"From: sender@example.test\r\nSubject: fixture\r\n\r\nCached content\r\n";
    let kept_cache = blobs.put_message_body(kept, mime).unwrap();
    let stale_cache = blobs.put_message_body(stale, mime).unwrap();
    store.set_message_body_ref(kept, &kept_cache).unwrap();
    store.set_message_body_ref(stale, &stale_cache).unwrap();
    assert!(!store.message_envelope(kept).unwrap().seen);
    {
        let mut remote = fixture.lock().unwrap();
        remote.calls.clear();
        remote.restarted = true;
    }

    assert_eq!(sync().await.unwrap().total_inserted, 1);
    let moved = store.message_envelope(kept).unwrap();
    assert_eq!(moved.id, kept);
    assert!(moved.seen);
    assert_eq!(
        store.folder_by_id(moved.folder_id).unwrap().special_use,
        Some(mailbox_core::SpecialUse::Archive)
    );
    assert_eq!(
        store.message_body_ref(kept).unwrap().as_deref(),
        Some(kept_cache.as_str())
    );
    assert_eq!(blobs.read(&kept_cache).unwrap(), mime);
    assert!(store.message_envelope(id("added")).is_ok());
    assert!(store.message_envelope(stale).is_err());
    assert!(!blobs.root().join(stale_cache).exists());
    assert_eq!(
        store
            .jmap_account_state(owner.id)
            .unwrap()
            .unwrap()
            .email_state
            .as_deref(),
        Some("new-state")
    );
    {
        let remote = fixture.lock().unwrap();
        let tags: Vec<_> = remote.calls.iter().map(|(tag, _)| tag.as_str()).collect();
        assert_eq!(
            tags,
            [
                "mailboxes",
                "email-changes",
                "email-state",
                "email-query",
                "email-get",
                "email-query",
                "email-changes"
            ]
        );
    }
    stop.send(()).unwrap();
    server.await.unwrap();
    mailbox_service::shutdown_services();
}
