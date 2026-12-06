use super::run_summary_stage;
use crate::tests::{
    account_for_test, attach_rfc822_body, folder_for_test, message_for_test,
    profile::isolated_profile,
};
use axum::{Json, Router, extract::State, http::HeaderMap, routing::post};
use mailbox_core::{
    AppConfig, CategoryBucket, CredentialKind, CredentialTarget, SecretStore, SpecialUse,
};
use mailbox_storage::{AppSecretStore, MailboxStore};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use uuid::Uuid;

async fn summary(
    State(hits): State<Arc<AtomicUsize>>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> Json<Value> {
    assert_eq!(headers["authorization"], "Bearer local-triage-key");
    assert_eq!(payload["model"], "b5b-fixture");
    assert!(
        payload["messages"]
            .to_string()
            .contains("Synthetic approval request")
    );
    let name = &payload["tools"][0]["function"]["name"];
    assert_eq!(name, "submit_message_summary");
    hits.fetch_add(1, Ordering::Relaxed);
    Json(json!({"choices": [{"message": {"tool_calls": [{
        "id": "summary", "type": "function", "function": {"name": name,
            "arguments": json!({"bullets": ["待办：批准合成申请"], "importance": 2}).to_string()
        }
    }]}}]}))
}

#[tokio::test]
async fn b5b_summary_stage_honors_latest_switch_then_persists_classification() {
    let Some(paths) = isolated_profile(concat!(
        "ai::triage::summary_stage::b5b_summary_stage::",
        "b5b_summary_stage_honors_latest_switch_then_persists_classification"
    )) else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/v1/", listener.local_addr().unwrap());
    let hits = Arc::new(AtomicUsize::new(0));
    let app = Router::new()
        .route("/v1/chat/completions", post(summary))
        .with_state(hits.clone());
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async {
                let _ = stopped.await;
            })
            .await
            .unwrap();
    });
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account_for_test("local-triage@example.test");
    store.insert_account(&owner).unwrap();
    let inbox = folder_for_test(owner.id, "INBOX", SpecialUse::Inbox);
    store.insert_folder(&inbox).unwrap();
    let mut candidate = message_for_test(owner.id, inbox.id, "Fixture request");
    candidate.date_epoch = Some(chrono::Utc::now().timestamp());
    store.insert_message_envelope(&candidate).unwrap();
    attach_rfc822_body(
        &store,
        &paths,
        candidate.id,
        "From: sender@example.test\r\n\r\nSynthetic approval request",
    );
    let mut config = AppConfig::default();
    config.ai_triage.auto_summary_enabled = true;
    config.llm.enabled = true;
    config.llm.base_url = Some(endpoint);
    config.llm.model = Some("b5b-fixture".into());
    config.llm.privacy_notice_acknowledged = true;
    config.llm.timeout_secs = 3;
    config.deid.enabled = false;
    let mut paused = config.clone();
    paused.ai_triage.auto_summary_enabled = false;
    paused.save_to_paths(&paths).unwrap();
    AppSecretStore
        .set_secret(
            &CredentialTarget::new(Uuid::nil(), CredentialKind::LlmApiKey),
            "local-triage-key",
        )
        .unwrap();

    assert_eq!(
        run_summary_stage(&config.ai_triage, &config).await,
        (0, 0, 1)
    );
    assert_eq!(hits.load(Ordering::Relaxed), 0);
    assert!(store.message_ai_summary(candidate.id).unwrap().is_none());
    config.save_to_paths(&paths).unwrap();
    assert_eq!(
        run_summary_stage(&config.ai_triage, &config).await,
        (1, 0, 0)
    );
    assert_eq!(hits.load(Ordering::Relaxed), 1);
    let saved = store.message_ai_summary(candidate.id).unwrap().unwrap();
    assert!(saved.summary.contains("批准合成申请"));
    let mut persisted = [store.message_envelope(candidate.id).unwrap()];
    store.enrich_message_envelopes(&mut persisted).unwrap();
    assert_eq!(
        persisted[0].category_bucket.as_deref(),
        Some(CategoryBucket::Action.as_str())
    );
    assert_eq!(
        run_summary_stage(&config.ai_triage, &config).await,
        (0, 0, 0)
    );
    assert_eq!(hits.load(Ordering::Relaxed), 1);
    stop.send(()).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap();
}
