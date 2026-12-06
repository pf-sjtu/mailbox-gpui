//! 空闲退出只由有效 detect 驱动，合成慢 NER 不依赖模型或真实监听。
use super::*;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use mailbox_deid::{
    Detector,
    ner::{BucketReport, NerDetect, NerError},
    types::Entity,
};
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use tower::ServiceExt;

fn state(detector: Detector) -> Arc<http::AppState> {
    let mut state = build_state("synthetic-token".into(), detector, 0.5);
    Arc::get_mut(&mut state).unwrap().started_at = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .expect("synthetic clock baseline");
    state
}

async fn request(
    state: Arc<http::AppState>,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: String,
) -> StatusCode {
    let mut req = Request::builder().method(method).uri(path);
    if let Some(token) = token {
        req = req.header("Authorization", format!("Bearer {token}"));
    }
    http::router(state)
        .oneshot(req.body(Body::from(body)).unwrap())
        .await
        .unwrap()
        .status()
}

#[tokio::test]
async fn idle_boundary_invalid_detect_does_not_extend_lifetime() {
    for (body, status) in [
        ("invalid-json".to_owned(), StatusCode::BAD_REQUEST),
        (
            serde_json::json!({"text":"x".repeat(MAX_TEXT_CHARS+1)}).to_string(),
            StatusCode::PAYLOAD_TOO_LARGE,
        ),
    ] {
        let state = state(Detector::rules_only());
        assert_eq!(
            request(
                state.clone(),
                "POST",
                "/v1/detect",
                Some("synthetic-token"),
                body
            )
            .await,
            status
        );
        assert_eq!(
            state.last_activity_ms.load(Ordering::Acquire),
            0,
            "invalid detect must not refresh activity"
        );
    }
}

#[tokio::test]
async fn idle_boundary_health_and_unauthorized_do_not_extend_lifetime() {
    let state = state(Detector::rules_only());
    assert_eq!(
        request(state.clone(), "GET", "/v1/health", None, String::new()).await,
        StatusCode::OK
    );
    assert_eq!(
        request(state.clone(), "POST", "/v1/detect", None, "{}".into()).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(state.last_activity_ms.load(Ordering::Acquire), 0);
}

#[tokio::test]
async fn idle_boundary_committed_shutdown_rejects_late_valid_detection() {
    let state = state(Detector::rules_only());
    wait_for_idle_shutdown(state.clone(), Some(Duration::from_millis(40))).await;
    assert_eq!(
        request(
            state.clone(),
            "POST",
            "/v1/detect",
            Some("synthetic-token"),
            "{\"text\":\"synthetic\"}".into()
        )
        .await,
        StatusCode::SERVICE_UNAVAILABLE,
        "shutdown decision must close admission before releasing activity lock"
    );
    assert_eq!(state.last_activity_ms.load(Ordering::Acquire), 0);
    assert_eq!(
        request(state, "GET", "/v1/health", None, String::new()).await,
        StatusCode::OK
    );
}

struct SlowNer(Arc<tokio::sync::Notify>);
impl NerDetect for SlowNer {
    fn detect(&self, _: &str) -> Result<Vec<Entity>, NerError> {
        self.0.notify_one();
        std::thread::sleep(Duration::from_millis(400));
        Ok(Vec::new())
    }
    fn model_version(&self) -> &'static str {
        "synthetic-slow"
    }
    fn npu_active(&self) -> bool {
        false
    }
    fn self_test(&self) -> Vec<BucketReport> {
        Vec::new()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn idle_boundary_inflight_inference_and_completion_get_full_idle_window() {
    let entered = Arc::new(tokio::sync::Notify::new());
    let state = state(Detector::with_ner(Box::new(SlowNer(entered.clone()))));
    let task = tokio::spawn(request(
        state.clone(),
        "POST",
        "/v1/detect",
        Some("synthetic-token"),
        "{\"text\":\"synthetic\"}".into(),
    ));
    tokio::time::timeout(Duration::from_secs(2), entered.notified())
        .await
        .unwrap();
    assert!(
        tokio::time::timeout(
            Duration::from_millis(80),
            wait_for_idle_shutdown(state.clone(), Some(Duration::from_millis(40)))
        )
        .await
        .is_err(),
        "inflight inference must prevent idle shutdown"
    );
    assert_eq!(task.await.unwrap(), StatusCode::OK);
    assert!(
        tokio::time::timeout(
            Duration::from_millis(20),
            wait_for_idle_shutdown(state.clone(), Some(Duration::from_millis(60)))
        )
        .await
        .is_err(),
        "completion must reset idle window"
    );
    tokio::time::timeout(
        Duration::from_millis(300),
        wait_for_idle_shutdown(state, Some(Duration::from_millis(60))),
    )
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn idle_boundary_cancelled_http_request_keeps_blocking_inference_protected() {
    let entered = Arc::new(tokio::sync::Notify::new());
    let state = state(Detector::with_ner(Box::new(SlowNer(entered.clone()))));
    let task = tokio::spawn(request(
        state.clone(),
        "POST",
        "/v1/detect",
        Some("synthetic-token"),
        "{\"text\":\"synthetic\"}".into(),
    ));
    tokio::time::timeout(Duration::from_secs(2), entered.notified())
        .await
        .unwrap();
    task.abort();
    assert!(
        tokio::time::timeout(
            Duration::from_millis(80),
            wait_for_idle_shutdown(state.clone(), Some(Duration::from_millis(40)))
        )
        .await
        .is_err(),
        "HTTP cancellation must not unprotect blocking inference"
    );
    tokio::time::timeout(
        Duration::from_secs(2),
        wait_for_idle_shutdown(state, Some(Duration::from_millis(60))),
    )
    .await
    .unwrap();
}
