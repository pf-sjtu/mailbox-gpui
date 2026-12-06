use super::{DeidSession, llm_send};
use axum::{Json, Router, extract::State, routing::post};
use mailbox_core::{AppConfig, AppPaths, LlmChatMessage, LlmChatRequest, LlmClientConfig, LlmRole};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;
use tokio::sync::Semaphore;

pub(crate) fn run_in_model_lock_profile(test: &str) -> bool {
    const CHILD: &str = "MAILBOX_TEST_ISOLATED_MODEL_LOCK";
    if std::env::var_os(CHILD).is_none() {
        let home = tempfile::tempdir().unwrap();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test, "--nocapture"])
            .env("USERPROFILE", home.path())
            .env("HOME", home.path())
            .env(CHILD, home.path())
            .output()
            .unwrap();
        assert!(
            output.status.success()
                && String::from_utf8_lossy(&output.stdout).contains("1 passed; 0 failed"),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return true;
    }

    let paths = AppPaths::default_paths().unwrap();
    assert!(
        paths
            .config_dir()
            .starts_with(std::env::var_os(CHILD).unwrap())
    );
    false
}

#[tokio::test]
async fn model_lock_revokes_structured_fallback_after_unlock() {
    if run_in_model_lock_profile(
        "ai::deid::model_lock_tests::model_lock_revokes_structured_fallback_after_unlock",
    ) {
        return;
    }
    let paths = AppPaths::default_paths().unwrap();
    let mut config = AppConfig::default();
    config.app_lock.enabled = true;
    config.save_to_paths(&paths).unwrap();
    crate::app_lock_state()
        .lock()
        .unwrap()
        .last_activity_epoch_secs = Some(1);
    let requests = Arc::new(AtomicUsize::new(0));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut runtime = LlmClientConfig::from_app_config(&config);
    runtime.base_url = format!("http://{}/v1/", listener.local_addr().unwrap())
        .parse()
        .unwrap();
    runtime.timeout = std::time::Duration::from_secs(2);
    let server_requests = Arc::clone(&requests);
    let server = tokio::spawn(async move {
        let app = Router::new().route("/v1/chat/completions", post(
            |State(count): State<Arc<AtomicUsize>>, Json(_): Json<Value>| async move {
                if count.fetch_add(1, Ordering::Relaxed) == 0 {
                    let mut state = crate::app_lock_state().lock().unwrap();
                    state.locked = true;
                    crate::on_app_locked(&mut state);
                    state.locked = false;
                    return Json(json!({"choices":[{"message":{"content":"{}"}}]}));
                }
                Json(json!({"choices":[{"message":{"content":"{\"bullets\":[\"fixture\"]}"}}]}))
            }
        )).with_state(server_requests);
        axum::serve(listener, app).await.unwrap();
    });
    let request = LlmChatRequest::chat(
        "fixture",
        vec![LlmChatMessage::new(LlmRole::User, "synthetic input")],
        100,
        "0",
    );
    let tool = mailbox_core::message_summary_submit_tool();
    let existing = DeidSession::passthrough();
    let result = llm_send(&existing, &runtime, None, &request, &tool).await;
    assert_eq!(
        requests.load(Ordering::Relaxed),
        1,
        "the old job sent a fallback after relock"
    );
    assert!(result.unwrap_err().to_string().contains("APP_LOCKED"));
    assert!(
        llm_send(&DeidSession::passthrough(), &runtime, None, &request, &tool)
            .await
            .is_ok()
    );
    assert_eq!(requests.load(Ordering::Relaxed), 2);
    server.abort();

    check_queued_requests_are_denied(config, &request).await;
}

async fn check_queued_requests_are_denied(mut config: AppConfig, request: &LlmChatRequest) {
    const KEY: Option<&str> = Some("synthetic-loopback-key");
    type Queue = (Arc<AtomicUsize>, Arc<Semaphore>, Arc<Semaphore>);
    let requests = Arc::new(AtomicUsize::new(0));
    let arrived = Arc::new(Semaphore::new(0));
    let release = Arc::new(Semaphore::new(0));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    config.llm.base_url = Some(format!("http://{}/v1/", listener.local_addr().unwrap()));
    config.llm.timeout_secs = 5;
    let runtime = LlmClientConfig::from_app_config(&config);
    let handler = async |State((requests, arrived, release)): State<Queue>,
                         Json(_): Json<Value>| {
        if requests.fetch_add(1, Ordering::Relaxed) < 2 {
            arrived.add_permits(1);
            release.acquire().await.unwrap().forget();
        }
        Json(json!({"choices":[{"message":{"content":"{\"bullets\":[\"fixture\"]}"}}]}))
    };
    let router = Router::new()
        .route("/v1/chat/completions", post(handler))
        .with_state((
            Arc::clone(&requests),
            Arc::clone(&arrived),
            Arc::clone(&release),
        ));
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let in_flight = [0, 1].map(|_| {
        let request = request.clone();
        let runtime = runtime.clone();
        tokio::spawn(async move {
            llm_send(
                &DeidSession::passthrough(),
                &runtime,
                KEY,
                &request,
                &mailbox_core::message_summary_submit_tool(),
            )
            .await
        })
    });
    tokio::time::timeout(Duration::from_secs(3), arrived.acquire_many(2))
        .await
        .unwrap()
        .unwrap()
        .forget();

    let session = DeidSession::passthrough();
    let tool = mailbox_core::message_summary_submit_tool();
    let mut structured = std::pin::pin!(llm_send(&session, &runtime, KEY, request, &tool));
    let mut probe = std::pin::pin!(crate::test_llm_config_connectivity(&config, KEY));
    tokio::select! {
        biased;
        _ = &mut structured => panic!("structured request did not wait for a permit"),
        _ = &mut probe => panic!("settings probe did not wait for a permit"),
        () = std::future::ready(()) => {}
    }
    {
        let mut state = crate::app_lock_state().lock().unwrap();
        state.locked = true;
        crate::on_app_locked(&mut state);
    }
    release.add_permits(2);
    let (structured, probe) = tokio::join!(structured, probe);
    assert!(structured.unwrap_err().to_string().contains("APP_LOCKED"));
    assert!(
        matches!(probe, Err(mailbox_core::AppError::Validation { code, .. }) if code == "APP_LOCKED")
    );
    for request in in_flight {
        assert!(request.await.unwrap().is_ok());
    }
    assert_eq!(requests.load(Ordering::Relaxed), 2);

    crate::app_lock_state().lock().unwrap().locked = false;
    assert!(
        crate::test_llm_config_connectivity(&config, KEY)
            .await
            .unwrap()
            .ok
    );
    assert_eq!(requests.load(Ordering::Relaxed), 3);
    server.abort();
}
