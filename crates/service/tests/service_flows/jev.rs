use super::{account, folder, isolated_profile, message, request};
use axum::{Json, Router, http::HeaderMap, routing::post};
use mailbox_core::{ProtocolKind, SpecialUse};
use mailbox_service::ai::{jev::commands, triage};
use mailbox_storage::{BlobStore, MailboxStore};
use serde_json::{Map, Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

const KEY: &str = "fixture-jev-token";

#[tokio::test]
async fn jev_privacy_setting_controls_loopback_probe_and_persisted_grades() {
    let Some(paths) =
        isolated_profile("jev::jev_privacy_setting_controls_loopback_probe_and_persisted_grades")
    else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}/v1/", listener.local_addr().unwrap());
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&calls);
    let app = Router::new().route(
        "/v1/systemone",
        post(move |headers: HeaderMap, Json(payload): Json<Value>| {
            let calls = Arc::clone(&observed);
            async move {
                assert_eq!(headers["authorization"], format!("Bearer {KEY}"));
                assert_eq!(payload["model"], "jev-fixture");
                let answers = payload["questions"]
                    .as_object()
                    .unwrap()
                    .keys()
                    .map(|name| {
                        let score = if name == "sample_code" { 0 } else { 4 };
                        (name.clone(), json!({"position": score}))
                    })
                    .collect::<Map<String, Value>>();
                calls.fetch_add(1, Ordering::Relaxed);
                Json(json!({"answers": answers}))
            }
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let config = |acknowledge| {
        request(json!({
            "enabled": true, "protocol": "systemone", "base_url": base_url, "model": "jev-fixture",
            "timeout_secs": 3, "max_input_chars": 2_000, "batch_size": 2, "concurrency": 1,
            "max_per_round": 8, "sweep_interval_secs": 60,
            "api_key": KEY, "acknowledge_privacy_notice": acknowledge
        }))
    };
    let rejected = commands::jev_config_set(config(false)).await.unwrap_err();
    assert!(rejected.contains("JEV_PRIVACY_NOTICE_REQUIRED"));
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    let saved = commands::jev_config_set(config(true)).await.unwrap();
    assert!(saved.has_api_key && saved.privacy_notice_acknowledged);
    assert!(
        !std::fs::read_to_string(paths.settings_file())
            .unwrap()
            .contains(KEY)
    );
    assert_eq!(commands::jev_config_get().unwrap().base_url, base_url);
    let probe = commands::jev_config_test(config(true)).await.unwrap();
    assert!(probe.ok, "{:?}", probe.error);
    assert_eq!(
        (probe.sample_level, probe.statement_level),
        (Some(0), Some(4))
    );
    assert_eq!(calls.load(Ordering::Relaxed), 1);

    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "jev@example.test", ProtocolKind::ImapSmtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let now = chrono::Utc::now().timestamp();
    let envelope = message(&store, &inbox, "Needs envelope grade", now);
    let body = message(&store, &inbox, "Needs body grade", now);
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    let reference = blobs
        .put_message_body(body, b"From: sender@example.test\r\n\r\nFixture grade")
        .unwrap();
    store.set_message_body_ref(body, &reference).unwrap();
    let pending = commands::jev_status().await.unwrap();
    assert!(pending.pending >= 2);
    let envelope_round = commands::jev_rank_now().await.unwrap();
    assert_eq!(
        (envelope_round.graded_envelope, envelope_round.graded_body),
        (2, 0)
    );
    let completed = commands::jev_rank_now().await.unwrap();
    assert_eq!((completed.graded_envelope, completed.graded_body), (1, 1));
    for (id, source) in [(envelope, "jev_envelope"), (body, "jev_body")] {
        let grade = triage::commands::ai_message_summary_get(request(json!({"message_id": id})))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(grade.grade_source.as_deref(), Some(source));
        assert_eq!(grade.raw_importance, Some(4));
    }
    assert!(calls.load(Ordering::Relaxed) >= 3);
    server.abort();
}
