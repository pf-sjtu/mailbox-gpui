use super::{account, folder, isolated_profile, message, request};
use mailbox_core::{AppConfig, ProtocolKind, SpecialUse};
use mailbox_service::unsubscribe;
use mailbox_storage::{BlobStore, MailboxStore};
use serde_json::json;
use std::time::Duration;

#[tokio::test]
async fn local_unsubscribe_scan_prefers_header_and_applies_body_exclusions() {
    let Some(paths) = isolated_profile(
        "unsubscribe::local_unsubscribe_scan_prefers_header_and_applies_body_exclusions",
    ) else {
        return;
    };
    let config = AppConfig::default();
    assert!(!config.llm.enabled);
    config.save_to_paths(&paths).unwrap();
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "unsubscribe@example.test", ProtocolKind::ImapSmtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let now = chrono::Utc::now().timestamp();
    let chosen = message(&store, &inbox, "Office newsletter", now);
    let excluded = message(&store, &inbox, "Project newsletter", now);
    message(&store, &inbox, "Body missing", now);
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    let header = "https://newsletter.example.test/unsubscribe?token=fixture";
    let accepted_body = format!(
        "From: sender@example.test\r\nList-Unsubscribe: <{header}>\r\n\r\nAlternate: https://elsewhere.example.test/unsubscribe"
    );
    let excluded_body = "From: sender@example.test\r\nList-Unsubscribe: <https://newsletter.example.test/exit>\r\n\r\nInternal project-only notice";
    for (id, raw) in [(chosen, accepted_body.as_str()), (excluded, excluded_body)] {
        let reference = blobs.put_message_body(id, raw.as_bytes()).unwrap();
        store.set_message_body_ref(id, &reference).unwrap();
    }
    let exclusions = unsubscribe::unsubscribe_exclude_keywords_set(request(json!({
        "keywords": ["  Project-only ", "project-only", " "]
    })))
    .unwrap();
    assert_eq!(exclusions.keywords, ["Project-only"]);
    assert_eq!(
        unsubscribe::unsubscribe_exclude_keywords_get()
            .unwrap()
            .keywords,
        exclusions.keywords
    );
    assert!(unsubscribe::unsubscribe_scan_latest().unwrap().is_none());
    let job = unsubscribe::unsubscribe_scan_start().unwrap();
    let result = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let status =
                unsubscribe::unsubscribe_scan_status(request(json!({"job_id": job.job_id})))
                    .unwrap();
            assert!(status.error.is_none(), "{:?}", status.error);
            if let Some(result) = status.result {
                break result;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        (
            result.scanned,
            result.keyword_hits,
            result.excluded,
            result.missing_body
        ),
        (3, 1, 1, 1)
    );
    assert!(!result.used_llm);
    assert_eq!(result.items.len(), 1);
    let candidate = &result.items[0];
    assert_eq!(candidate.message_id, chosen.to_string());
    assert_eq!(candidate.unsubscribe_url, header);
    assert_eq!(candidate.target_domain, "newsletter.example.test");
    assert_eq!(candidate.domain_count_7d, 3);
    assert_eq!(
        unsubscribe::unsubscribe_scan_latest()
            .unwrap()
            .unwrap()
            .job_id,
        job.job_id
    );
    assert!(!unsubscribe::unsubscribe_scan_cancel(request(json!({"job_id": job.job_id}))).unwrap());
}
