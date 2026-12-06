use super::*;
use crate::ai::jobs::exec::persist_message_summary_result;
use crate::tests::{account_for_test, folder_for_test, message_for_test};
use axum::{Json, Router, extract::State, routing::post};
use mailbox_core::{LlmChatMessage, LlmRole, SpecialUse};
use mailbox_storage::DbService;
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;

#[tokio::test]
async fn prepared_summary_uses_live_settings_and_pauses_without_counting_failure() {
    if crate::ai::deid::model_lock_tests::run_in_model_lock_profile(
        "ai::jobs::summary_dispatch::tests::prepared_summary_uses_live_settings_and_pauses_without_counting_failure",
    ) {
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(directory.path());
    let mut config = AppConfig::default();
    config.llm.enabled = true;
    config.llm.privacy_notice_acknowledged = true;
    config.ai_triage.auto_summary_enabled = true;
    config.save_to_paths(&paths).unwrap();
    let db = DbService::open_app(&paths).unwrap();
    let account = account_for_test("isolated@loopback.invalid");
    let folder = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let mail = message_for_test(account.id, folder.id, "synthetic message");
    let id = mail.id;
    db.write(move |store| {
        store.insert_account(&account)?;
        store.insert_folder(&folder)?;
        store.insert_message_envelope(&mail)?;
        store.record_message_ai_failure(id, "existing fixture failure", 10)
    })
    .await
    .unwrap();
    let existing = db
        .read(move |store| store.message_ai_summary(id))
        .await
        .unwrap()
        .unwrap();

    let requests = Arc::new(AtomicUsize::new(0));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut runtime = LlmClientConfig::from_app_config(&config);
    runtime.base_url = format!("http://{}/v1/", listener.local_addr().unwrap())
        .parse()
        .unwrap();
    runtime.timeout = Duration::from_secs(2);
    let handler = async |State((requests, paths)): State<(Arc<AtomicUsize>, AppPaths)>,
                         Json(_): Json<Value>| {
        let number = requests.fetch_add(1, Ordering::Relaxed);
        if number == 0 {
            AppConfig::update_at_paths(&paths, |cfg| cfg.ai_triage.auto_summary_enabled = false)
                .unwrap();
            Json(json!({"choices":[{"message":{"content":"{}"}}]}))
        } else {
            Json(
                json!({"choices":[{"message":{"content":"{\"bullets\":[\"synthetic summary\"]}"}}]}),
            )
        }
    };
    let server_state = (Arc::clone(&requests), paths.clone());
    let server = tokio::spawn(async move {
        let app = Router::new()
            .route("/v1/chat/completions", post(handler))
            .with_state(server_state);
        axum::serve(listener, app).await.unwrap();
    });
    let request = LlmChatRequest::chat(
        "local-fixture",
        vec![LlmChatMessage::new(LlmRole::User, "synthetic input")],
        100,
        "0.2",
    );
    let deid = DeidSession::passthrough();
    let dispatch = |pipeline| {
        dispatch_prepared_message_summary(&deid, &runtime, None, &request, &paths, pipeline)
    };

    AppConfig::update_at_paths(&paths, |cfg| cfg.ai_triage.auto_summary_enabled = false).unwrap();
    let failure = || Err::<(), _>("fixture preparation error".to_owned());
    assert!(
        finish_summary_preparation(&paths, Pipeline::Triage, failure())
            .unwrap()
            .is_none()
    );
    assert!(finish_summary_preparation(&paths, Pipeline::Manual, failure()).is_err());
    assert_eq!(dispatch(Pipeline::Triage).await.unwrap(), None);
    assert_eq!(requests.load(Ordering::Relaxed), 0);

    AppConfig::update_at_paths(&paths, |cfg| cfg.ai_triage.auto_summary_enabled = true).unwrap();
    assert!(finish_summary_preparation(&paths, Pipeline::Triage, failure()).is_err());
    assert_eq!(dispatch(Pipeline::Triage).await.unwrap(), None);
    assert_eq!(requests.load(Ordering::Relaxed), 1);
    assert!(
        persist_message_summary_result(&db, id, &config, 20, Ok(None))
            .await
            .unwrap()
            .is_none()
    );
    let locked = || {
        Err(mailbox_core::AppError::validation(
            "APP_LOCKED",
            "fixture lock",
        ))
    };
    assert!(
        persist_message_summary_result(
            &db,
            id,
            &config,
            30,
            summary_result(locked(), Pipeline::Triage)
        )
        .await
        .unwrap()
        .is_none()
    );
    assert!(
        persist_message_summary_result(
            &db,
            id,
            &config,
            40,
            summary_result(locked(), Pipeline::Manual)
        )
        .await
        .unwrap_err()
        .starts_with("APP_LOCKED:")
    );
    let after = db
        .read(move |store| store.message_ai_summary(id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(after.attempts, existing.attempts);
    assert_eq!(after.last_error, existing.last_error);
    assert_eq!(after.updated_at_epoch, existing.updated_at_epoch);

    assert!(dispatch(Pipeline::Manual).await.unwrap().is_some());
    AppConfig::update_at_paths(&paths, |cfg| cfg.llm.enabled = false).unwrap();
    assert!(
        dispatch(Pipeline::Manual)
            .await
            .unwrap_err()
            .contains("AI_PRIVACY_DISABLED")
    );
    assert_eq!(requests.load(Ordering::Relaxed), 2);

    AppConfig::update_at_paths(&paths, |cfg| {
        cfg.llm.enabled = true;
        cfg.ai_triage.auto_summary_enabled = true;
    })
    .unwrap();
    assert!(dispatch(Pipeline::Triage).await.unwrap().is_some());
    assert_eq!(requests.load(Ordering::Relaxed), 3);
    server.abort();
    db.shutdown();
}
