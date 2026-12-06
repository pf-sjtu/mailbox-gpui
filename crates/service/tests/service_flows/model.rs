use super::{
    account, folder, isolated_profile, message, profile::isolated_profile_with_options, request,
};
use axum::{Json, Router, extract::State, http::HeaderMap, routing::post};
use mailbox_core::{
    AppConfig, AppPaths, CredentialKind, CredentialTarget, ProtocolKind, SecretStore, SpecialUse,
};
use mailbox_service::{ai, dtos::AiJobStatusDto};
use mailbox_storage::{AppSecretStore, BlobStore, MailboxStore};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use uuid::Uuid;

const FIXTURE_KEY: &str = "synthetic-loopback-api-key";
const FIXTURE_BODY: &str = "Fixture delivery will occur on Tuesday.";
type Captured = Arc<Mutex<Vec<Value>>>;

async fn fixture_response(
    State(captured): State<Captured>,
    headers: HeaderMap,
    Json(payload): Json<Value>,
) -> Json<Value> {
    assert_eq!(headers["authorization"], format!("Bearer {FIXTURE_KEY}"));
    assert_eq!(payload["model"], "mailbox-fixture");
    let tool = payload["tools"][0]["function"]["name"].as_str().unwrap();
    let output = match tool {
        "submit_message_summary" => json!({"bullets": ["Tuesday delivery"], "importance": 3}),
        "submit_thread_summary" => {
            json!({"overview": "Tuesday delivery", "action_items": ["Confirm timing"]})
        }
        "submit_draft_reply" => json!({"body": "Tuesday works for the fixture."}),
        "submit_inbox_summary" => json!({"overview": "One synthetic delivery", "items": []}),
        unexpected => panic!("unexpected model tool: {unexpected}"),
    };
    let reply = json!({"choices": [{"message": {"tool_calls": [{
        "id": "fixture-call", "type": "function", "function": {
            "name": tool, "arguments": output.to_string()
        }
    }]}}]});
    captured.lock().unwrap().push(payload);
    Json(reply)
}

async fn finished(job_id: &str) -> AiJobStatusDto {
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let status = ai::ai_job_status(request(json!({"job_id": job_id}))).unwrap();
            if !matches!(status.status.as_str(), "queued" | "running") {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .unwrap()
}

fn prepare_model(paths: &AppPaths, endpoint: &str) -> AppConfig {
    let mut config = AppConfig::default();
    config.llm.enabled = true;
    config.llm.privacy_notice_acknowledged = true;
    config.llm.base_url = Some(endpoint.to_owned());
    config.llm.model = Some("mailbox-fixture".to_owned());
    config.llm.timeout_secs = 3;
    config.deid.enabled = false;
    config.save_to_paths(paths).unwrap();
    let key = CredentialTarget::new(Uuid::nil(), CredentialKind::LlmApiKey);
    AppSecretStore.set_secret(&key, FIXTURE_KEY).unwrap();
    let status = ai::llm_config_get().unwrap();
    assert!(status.enabled && status.has_api_key);
    assert_eq!(status.base_url.as_deref(), Some(endpoint));
    assert!(
        !std::fs::read_to_string(paths.settings_file())
            .unwrap()
            .contains(FIXTURE_KEY)
    );
    config
}

#[tokio::test]
async fn synthetic_model_jobs_use_cached_input_and_persist_only_summary_results() {
    let Some(paths) = isolated_profile(
        "model::synthetic_model_jobs_use_cached_input_and_persist_only_summary_results",
    ) else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/v1/", listener.local_addr().unwrap());
    let captured = Captured::default();
    let app = Router::new()
        .route("/v1/chat/completions", post(fixture_response))
        .with_state(Arc::clone(&captured));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut config = prepare_model(&paths, &endpoint);

    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "model@example.test", ProtocolKind::ImapSmtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let timestamp = chrono::Utc::now().timestamp() - 3_600;
    let ready = message(&store, &inbox, "fixture delivery", timestamp);
    let missing = message(&store, &inbox, "body unavailable", timestamp);
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    let raw = format!(
        "From: sender@example.test\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{FIXTURE_BODY}"
    );
    let reference = blobs.put_message_body(ready, raw.as_bytes()).unwrap();
    store.set_message_body_ref(ready, &reference).unwrap();
    let thread = Uuid::new_v4();
    store.set_message_thread(ready, thread).unwrap();
    store.set_message_thread(missing, thread).unwrap();

    let summarize = |id| ai::ai_summarize_message(request(json!({"message_id": id}))).unwrap();
    let job = summarize(ready);
    assert_eq!(summarize(ready).job_id, job.job_id);
    let result = finished(&job.job_id).await;
    assert_eq!(result.status, "succeeded", "{:?}", result.error);
    assert_eq!(result.result.as_deref(), Some("- Tuesday delivery"));
    let read_summary =
        |id| ai::triage::commands::ai_message_summary_get(request(json!({"message_id": id})));
    let persisted = read_summary(ready).await.unwrap().unwrap();
    assert_eq!(persisted.status, "done");
    assert_eq!(persisted.raw_importance, Some(3));

    let failed = finished(&summarize(missing).job_id).await;
    assert_eq!(failed.status, "failed");
    assert!(failed.error.unwrap().contains("AI_SUMMARY_BODY_MISSING"));
    assert_eq!(
        read_summary(missing).await.unwrap().unwrap().status,
        "failed"
    );

    let thread_job = ai::ai_summarize_thread(request(json!({"thread_id": thread}))).unwrap();
    let threaded = finished(&thread_job.job_id).await;
    assert_eq!(threaded.status, "succeeded", "{:?}", threaded.error);
    let output = threaded.result.unwrap();
    assert!(output.contains("Confirm timing") && output.contains("1 封邮件"));

    let draft_job = ai::ai_draft_reply(request(json!({
        "message_id": ready, "prompt": "Accept the delivery window", "tone": "Brief"
    })))
    .unwrap();
    let drafted = finished(&draft_job.job_id).await;
    assert_eq!(drafted.status, "succeeded", "{:?}", drafted.error);
    assert_eq!(
        drafted.result.as_deref(),
        Some("Tuesday works for the fixture.")
    );
    assert_eq!(store.message_count().unwrap(), 2);

    let inbox_job = ai::ai_inbox_summary_start(request(json!({
        "week_start_epoch": timestamp - 86_400, "read_since_epoch": timestamp - 86_400,
        "utc_offset_secs": 0
    })))
    .unwrap();
    let summarized = finished(&inbox_job.job_id).await;
    assert_eq!(summarized.status, "succeeded", "{:?}", summarized.error);
    let report: Value = serde_json::from_str(&summarized.result.unwrap()).unwrap();
    assert_eq!(report["overview"], "One synthetic delivery");
    assert_eq!(report["meta"]["included"], 1);
    let cached = ai::ai_inbox_summary_cached().unwrap().unwrap();
    assert_eq!(cached.report["meta"]["skipped_no_body"], 1);
    assert!(!cached.is_generating);

    config.llm.privacy_notice_acknowledged = false;
    config.save_to_paths(&paths).unwrap();
    let denied = finished(&summarize(ready).job_id).await;
    assert_eq!(denied.status, "failed");
    assert!(denied.error.unwrap().contains("AI_PRIVACY_NOTICE_REQUIRED"));
    assert!(ai::ai_inbox_summary_cached().unwrap().is_none());
    config.llm.privacy_notice_acknowledged = true;
    config.deid.enabled = true;
    config.deid.min_score = "invalid fixture score".to_owned();
    config.save_to_paths(&paths).unwrap();
    let denied = finished(&summarize(ready).job_id).await;
    assert_eq!(denied.status, "failed");
    assert!(denied.error.unwrap().contains("DEID_MIN_SCORE_INVALID"));
    let captured = captured.lock().unwrap();
    assert_eq!(captured.len(), 4);
    for seen in &*captured {
        assert!(seen["messages"].to_string().contains(FIXTURE_BODY));
        assert!(!seen["messages"].to_string().contains("body unavailable"));
    }
    server.abort();
}

#[tokio::test]
async fn importance_audit_receipt_contains_scores_without_model_inputs() {
    let work = tempfile::tempdir().unwrap();
    let receipt_arg = format!(
        "--diagnostic-receipt={}",
        work.path().join("scores.json").display()
    );
    let Some(paths) = isolated_profile_with_options(
        "model::importance_audit_receipt_contains_scores_without_model_inputs",
        &["--diagnostic-importance", &receipt_arg],
        None,
    ) else {
        return;
    };
    let receipt = std::env::args()
        .find_map(|arg| arg.strip_prefix("--diagnostic-receipt=").map(PathBuf::from))
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/v1/", listener.local_addr().unwrap());
    let captured = Captured::default();
    let app = Router::new()
        .route("/v1/chat/completions", post(fixture_response))
        .with_state(Arc::clone(&captured));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let mut config = prepare_model(&paths, &endpoint);
    let audit = || tokio::task::spawn_blocking(mailbox_service::run_cli_mode_if_requested);
    assert_eq!(audit().await.unwrap(), Some(0));
    let bytes = fs::read(receipt).unwrap();
    let report: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(report["caseSet"], "synthetic-importance-v1");
    assert_eq!(report["complete"], true);
    assert_eq!(report["totals"]["cases"], 24);
    assert_eq!(report["totals"]["scored"], 24);
    assert_eq!(report["totals"]["exact"], 4);
    assert_eq!(report["totals"]["unknown"], 0);
    let scores = report["scores"].as_array().unwrap();
    assert!(
        scores
            .iter()
            .all(|score| score["actual"] == 3 && score["status"] == "scored")
    );
    let text = String::from_utf8(bytes).unwrap();
    assert!(!text.contains("audit@example.test"));
    assert!(!text.contains("Tuesday delivery"));
    assert!(!text.contains(FIXTURE_KEY));
    config.llm.privacy_notice_acknowledged = false;
    config.save_to_paths(&paths).unwrap();
    assert_eq!(audit().await.unwrap(), Some(1));
    assert_eq!(captured.lock().unwrap().len(), 24);
    server.abort();
}
