use super::*;
use axum::{Json, Router, http::StatusCode, routing::post};
mod isolation;
static RATE_TEST_GATE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[test]
fn earlier_success_does_not_erase_an_active_concurrent_rate_limit() {
    let _gate = RATE_TEST_GATE.blocking_lock();
    clear_rate_limit();
    let now = now_epoch_secs();
    note_rate_limit(now);
    clear_rate_limit_after_success();
    let remaining = jev_rate_limited_seconds(now);
    clear_rate_limit();
    assert_eq!(
        remaining, 60,
        "success of another request must preserve the active 429 pause"
    );
}

#[tokio::test]
async fn delayed_rate_limit_starts_cooldown_at_error_time() {
    let _gate = RATE_TEST_GATE.lock().await;
    clear_rate_limit();
    let router = Router::new().route(
        "/systemone",
        post(|| async { StatusCode::TOO_MANY_REQUESTS }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let dir = tempfile::tempdir().unwrap();
    let db = mailbox_storage::DbService::open_app(&AppPaths::from_config_dir(dir.path())).unwrap();
    let mut config = AppConfig::default();
    let session = crate::ai::deid_session_begin(&config, db.clone(), None)
        .await
        .unwrap();
    let session = Arc::new(tokio::sync::Mutex::new(session));
    config.jev.base_url = base_url;
    let client = config.jev.client_config().unwrap();
    let result = rank_batch(
        &db,
        &session,
        &client,
        None,
        vec![item(JevGradeStage::Envelope, 5)],
        now_epoch_secs() - 120,
    )
    .await;
    let remaining = jev_rate_limited_seconds(now_epoch_secs());
    server.abort();
    clear_rate_limit();
    assert_eq!(result.failed, 1);
    assert!(
        remaining >= 55,
        "429 should start a fresh cooldown, got {remaining}s"
    );
}

#[tokio::test]
async fn parallel_batches_do_not_hold_session_during_network_wait() {
    let _gate = RATE_TEST_GATE.lock().await;
    let barrier = Arc::new(tokio::sync::Barrier::new(2));
    let router = Router::new().route(
        "/systemone",
        post({
            let barrier = barrier.clone();
            move || {
                let barrier = barrier.clone();
                async move {
                    barrier.wait().await;
                    Json(serde_json::json!({"answers": {}}))
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let dir = tempfile::tempdir().unwrap();
    let db = mailbox_storage::DbService::open_app(&AppPaths::from_config_dir(dir.path())).unwrap();
    let config = AppConfig::default();
    let session = crate::ai::deid_session_begin(&config, db.clone(), None)
        .await
        .unwrap();
    let session = Arc::new(tokio::sync::Mutex::new(session));
    let mut config = config;
    config.jev.base_url = base_url;
    let client = config.jev.client_config().unwrap();
    let now = now_epoch_secs();
    let result = tokio::time::timeout(std::time::Duration::from_secs(3), async {
        tokio::join!(
            rank_batch(
                &db,
                &session,
                &client,
                None,
                vec![item(JevGradeStage::Envelope, 5)],
                now
            ),
            rank_batch(
                &db,
                &session,
                &client,
                None,
                vec![item(JevGradeStage::Envelope, 5)],
                now
            )
        )
    })
    .await;
    server.abort();
    assert!(
        result.is_ok(),
        "two requests must reach the server together"
    );
}

fn item(stage: JevGradeStage, chars: usize) -> JevItem {
    JevItem {
        message_id: Uuid::new_v4(),
        stage,
        text: "x".repeat(chars),
        truncated: false,
    }
}

#[test]
fn batches_respect_size_and_char_budget() {
    let items = vec![item(JevGradeStage::Body, 10), item(JevGradeStage::Body, 10)];
    assert_eq!(build_batches(items, 5).len(), 1);

    let items = (0..7).map(|_| item(JevGradeStage::Body, 10)).collect();
    let batches = build_batches(items, 5);
    assert_eq!(batches.len(), 2, "5 + 2 两批");
    assert_eq!(batches[0].len(), 5);

    // 单条就超过预算时单独成批，不与其他邮件混批。
    let items = vec![
        item(JevGradeStage::Body, JEV_BATCH_CHAR_BUDGET + 1),
        item(JevGradeStage::Body, 10),
    ];
    let batches = build_batches(items, 5);
    assert_eq!(batches.len(), 2);
    assert_eq!(batches[0].len(), 1);
}

#[test]
fn batches_never_mix_stages() {
    let items = vec![
        item(JevGradeStage::Envelope, 10),
        item(JevGradeStage::Body, 10),
        item(JevGradeStage::Envelope, 10),
    ];
    let batches = build_batches(items, 5);
    assert_eq!(batches.len(), 2, "信封级与正文级必须分属不同批次");
    assert!(
        batches
            .iter()
            .all(|batch| batch.iter().all(|item| item.stage == batch[0].stage))
    );
}

#[test]
fn rate_limit_detection_matches_gateway_message() {
    let limited = mailbox_core::AppError::Network {
        code: "JEV_HTTP_STATUS_FAILED".to_owned(),
        message: "Jev endpoint returned HTTP 429 Too Many Requests: FreeUsageLimitError".to_owned(),
        retryable: true,
    };
    assert!(is_rate_limited(&limited));
    let auth = mailbox_core::AppError::Auth {
        code: "JEV_AUTH_FAILED".to_owned(),
        message: "rejected".to_owned(),
        retryable: false,
    };
    assert!(!is_rate_limited(&auth));
}

#[test]
fn rate_limit_pauses_globally_and_backs_off_exponentially() {
    let _gate = RATE_TEST_GATE.blocking_lock();
    let now = 10_000_i64;
    clear_rate_limit();
    assert_eq!(jev_rate_limited_seconds(now), 0);

    note_rate_limit(now);
    assert_eq!(jev_rate_limited_seconds(now), 60, "首次暂停 60s");
    assert_eq!(
        jev_rate_limited_seconds(now + 61),
        0,
        "到期即解除（截止时刻已过）"
    );

    // 同窗口内的并发重复上报不翻倍（避免一次限流被 N 个批次放大成半小时）。
    note_rate_limit(now);
    note_rate_limit(now);
    note_rate_limit(now);
    assert_eq!(jev_rate_limited_seconds(now), 60, "同窗口重复上报不放大");

    // 每个新的限流窗口（上次暂停已过）推进一次退避，直到封顶。
    let mut at = now + 61;
    let mut last_pause = 0_i64;
    for _ in 0..12 {
        note_rate_limit(at);
        last_pause = jev_rate_limited_seconds(at);
        at += last_pause.max(1);
    }
    assert_eq!(last_pause, JEV_RATE_LIMIT_MAX_SECS, "退避应指数增长到封顶");

    clear_rate_limit();
    assert_eq!(jev_rate_limited_seconds(now), 0);
    note_rate_limit(now);
    assert_eq!(jev_rate_limited_seconds(now), 60, "复位后回到最小退避");
    clear_rate_limit();
}

#[test]
fn cooldown_blocks_retry_then_expires() {
    let message_id = Uuid::new_v4();
    let now = 1_000_i64;
    assert!(!is_cooling(message_id, now));
    mark_failed(message_id, now);
    assert!(is_cooling(message_id, now));
    assert!(is_cooling(message_id, now + JEV_FAILURE_COOLDOWN_SECS - 1));
    assert!(!is_cooling(message_id, now + JEV_FAILURE_COOLDOWN_SECS));
    clear_failed(message_id);
    assert!(!is_cooling(message_id, now));
}
