use super::{account, folder, isolated_profile, message, request};
use mailbox_core::{ProtocolKind, SpecialUse};
use mailbox_service::ai::triage::commands;
use mailbox_storage::{BlobStore, MailboxStore};
use serde_json::json;

#[tokio::test]
async fn triage_retry_cooldown_and_cleanup_review_are_persistent() {
    let Some(paths) =
        isolated_profile("triage::triage_retry_cooldown_and_cleanup_review_are_persistent")
    else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "triage@example.test", ProtocolKind::ImapSmtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let now = chrono::Utc::now().timestamp();
    message(&store, &inbox, "Body still pending", now);
    let retry = message(&store, &inbox, "May retry summary", now);
    let reviewed = message(&store, &inbox, "Cleanup candidate", now);
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    for id in [retry, reviewed] {
        let body = blobs
            .put_message_body(id, b"From: sender@example.test\r\n\r\nFixture")
            .unwrap();
        store.set_message_body_ref(id, &body).unwrap();
    }
    store
        .record_message_ai_failure(retry, "model fixture error", now)
        .unwrap();
    store
        .upsert_message_ai_summary_with_optional_importance(
            reviewed,
            "Synthetic summary",
            Some(1),
            Some("fixture"),
            false,
            now,
        )
        .unwrap();

    let mut preferences = commands::ai_triage_config_get().unwrap();
    preferences.scope_days = 0;
    preferences.body_concurrency = 99;
    preferences.llm_concurrency = 0;
    preferences.cleanup_threshold = 1;
    preferences.keep_bonus = 2;
    let saved = commands::ai_triage_config_set(preferences).unwrap();
    assert_eq!(
        (
            saved.scope_days,
            saved.body_concurrency,
            saved.llm_concurrency
        ),
        (1, 8, 1)
    );
    let before = commands::ai_triage_status().await.unwrap();
    assert_eq!(
        (
            before.pending_bodies,
            before.pending_summaries,
            before.failed
        ),
        (1, 0, 1)
    );
    commands::ai_triage_run_now().await.unwrap();
    let ready = commands::ai_triage_status().await.unwrap();
    assert_eq!(
        (ready.pending_bodies, ready.pending_summaries, ready.failed),
        (1, 1, 1)
    );

    let cleanup = || commands::ai_cleanup_candidates(request(json!({"limit": 10})));
    let due = cleanup().await.unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].message.message_id, reviewed.to_string());
    let kept = commands::ai_message_keep(request(json!({"message_id": reviewed})))
        .await
        .unwrap();
    assert!(kept.reviewed);
    assert_eq!((kept.raw_importance, kept.importance), (Some(1), Some(3)));
    assert!(cleanup().await.unwrap().is_empty());
    let restored = commands::ai_message_unkeep(request(json!({"message_id": reviewed})))
        .await
        .unwrap();
    assert!(!restored.reviewed);
    assert_eq!(restored.importance, Some(1));
    assert_eq!(cleanup().await.unwrap()[0].summary, "Synthetic summary");
}
