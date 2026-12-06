use super::*;
use crate::tests::{account_for_test, folder_for_test, message_for_test};
use axum::routing::get;

fn isolation_router(received: Arc<Mutex<Option<Value>>>) -> Router {
    Router::new()
        .route(
            "/v1/health",
            get(|| async {
                Json(serde_json::json!({
                    "status":"ok", "protocol_version":"1.0", "model_version":"fake",
                    "policy_version":"fake", "npu_active":true, "degraded":false
                }))
            }),
        )
        .route(
            "/v1/detect",
            post(|Json(body): Json<Value>| async move {
                let invalid = body["text"] == "bad";
                Json(serde_json::json!({
                    "protocol_version":"1.0", "model_version":"fake", "policy_version":"fake",
                    "npu_active":true,
                    "entities": if invalid { vec![serde_json::json!({
                        "start":0, "end":999, "kind":"PERSON", "text":"bad",
                        "score":1.0, "detector":"rule"
                    })] } else { vec![] }
                }))
            }),
        )
        .route(
            "/systemone",
            post(move |Json(body): Json<Value>| {
                let received = received.clone();
                async move {
                    *received.lock().unwrap() = Some(body);
                    // 故意返回额外答案：调用方不能相信网关不会答未提供state的题。
                    Json(serde_json::json!({"answers":{
                        "m1":{"type":"score","position":4},
                        "m2":{"type":"score","position":3}
                    }}))
                }
            }),
        )
}

#[tokio::test]
async fn failed_redaction_is_neither_questioned_nor_persisted() {
    let _gate = RATE_TEST_GATE.lock().await;
    clear_rate_limit();
    let captured = Arc::new(Mutex::new(None::<Value>));
    let router = isolation_router(captured.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let dir = tempfile::tempdir().unwrap();
    let db = mailbox_storage::DbService::open_app(&AppPaths::from_config_dir(dir.path())).unwrap();
    let account = account_for_test("synthetic@example.com");
    let folder = folder_for_test(account.id, "Inbox", mailbox_core::SpecialUse::Inbox);
    let bad = message_for_test(account.id, folder.id, "bad");
    let good = message_for_test(account.id, folder.id, "good");
    let (bad_id, good_id) = (bad.id, good.id);
    db.write(move |store| {
        store.insert_account(&account)?;
        store.insert_folder(&folder)?;
        store.insert_message_envelope(&bad)?;
        store.insert_message_envelope(&good)?;
        Ok(())
    })
    .await
    .unwrap();
    let mut config = AppConfig::default();
    config.deid.enabled = true;
    config.deid.base_url = base_url.clone();
    config.deid.timeout_secs = 2;
    config.jev.base_url = base_url;
    let session = crate::ai::deid_session_begin(&config, db.clone(), None)
        .await
        .unwrap();
    let session = Arc::new(tokio::sync::Mutex::new(session));
    let batch = vec![
        JevItem {
            message_id: bad_id,
            stage: JevGradeStage::Envelope,
            text: "bad".to_owned(),
            truncated: false,
        },
        JevItem {
            message_id: good_id,
            stage: JevGradeStage::Envelope,
            text: "good".to_owned(),
            truncated: false,
        },
    ];
    let result = rank_batch(
        &db,
        &session,
        &config.jev.client_config().unwrap(),
        None,
        batch,
        now_epoch_secs(),
    )
    .await;
    let (bad_summary, good_summary) = db
        .read(move |store| {
            Ok((
                store.message_ai_summary(bad_id)?,
                store.message_ai_summary(good_id)?,
            ))
        })
        .await
        .unwrap();
    server.abort();
    let request = captured
        .lock()
        .unwrap()
        .clone()
        .expect("successful text is still ranked");
    assert_eq!(result.failed, 1);
    assert!(request["state"].get("m1").is_none());
    assert!(
        request["questions"].get("m1").is_none(),
        "failed text must not generate a question"
    );
    assert!(
        request["questions"].get("m2").is_some(),
        "keep original key mapping"
    );
    assert!(
        bad_summary.is_none(),
        "extra gateway answers cannot grade failed text"
    );
    assert_eq!(good_summary.unwrap().importance, Some(3));
}
