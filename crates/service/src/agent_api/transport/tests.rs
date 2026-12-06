use super::*;
use crate::agent_api::{ConfirmationDecision, ConfirmationSummary, confirm};
use std::{sync::atomic::AtomicUsize, time::Duration};

fn fixture() -> (tempfile::TempDir, Listener) {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(dir.path());
    let listener = Listener::start(paths, AppHost::headless(), false).unwrap();
    (dir, listener)
}

fn submit(
    listener: &Listener,
    key: &str,
    executions: Arc<AtomicUsize>,
) -> tokio::task::JoinHandle<Reply> {
    let api = listener.api.clone();
    let params = json!({"requestId":key,"timeoutSec":if key == "timeout" { 1 } else { 30 }});
    tokio::spawn(async move {
        confirm::request(&api, "messages.delete", &params, async move {
            let summary = ConfirmationSummary::Delete {
                count: 1,
                preview: vec![("subject".into(), "sender@example.test".into())],
            };
            Ok((summary, move |_, id| async move {
                executions.fetch_add(1, Ordering::AcqRel);
                Ok(json!({"status":"queued","confirmationId":id}))
            }))
        })
        .await
    })
}

async fn next(events: &mut tokio::sync::broadcast::Receiver<AppEvent>) -> Uuid {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let AppEvent::AgentConfirmRequested(id) = events.recv().await.unwrap() {
                return id;
            }
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn confirmation_runs_once_for_concurrent_and_completed_retries() {
    let (_dir, listener) = fixture();
    let mut events = listener.api.host.subscribe();
    let count = Arc::new(AtomicUsize::new(0));
    let first = submit(&listener, "same", count.clone());
    let id = next(&mut events).await;
    let duplicate = submit(&listener, "same", count.clone());
    assert_eq!(listener.pending().unwrap().id, id);
    assert!(!listener.resolve(id, ConfirmationDecision::SaveDraft));
    assert!(listener.resolve(id, ConfirmationDecision::Approve));
    assert!(!listener.resolve(id, ConfirmationDecision::Approve));
    let reply = first.await.unwrap().unwrap();
    assert_eq!(reply, duplicate.await.unwrap().unwrap());
    assert_eq!(
        reply,
        submit(&listener, "same", count.clone())
            .await
            .unwrap()
            .unwrap()
    );
    assert_eq!(count.load(Ordering::Acquire), 1);
    assert!(listener.pending().is_none());
}

#[tokio::test]
async fn confirmation_reject_timeout_and_lock_never_execute() {
    let (_dir, listener) = fixture();
    let mut events = listener.api.host.subscribe();
    let count = Arc::new(AtomicUsize::new(0));
    let reject = submit(&listener, "reject", count.clone());
    let id = next(&mut events).await;
    assert!(listener.resolve(id, ConfirmationDecision::Reject));
    assert_eq!(reject.await.unwrap().unwrap()["status"], "rejected");
    let timeout = submit(&listener, "timeout", count.clone());
    let id = next(&mut events).await;
    assert_eq!(timeout.await.unwrap().unwrap()["status"], "timeout");
    assert!(!listener.resolve(id, ConfirmationDecision::Approve));
    let locked = submit(&listener, "locked", count.clone());
    let id = next(&mut events).await;
    listener.cancel_pending(ApiError::locked());
    assert_eq!(locked.await.unwrap().unwrap_err().code, "APP_LOCKED");
    assert!(!listener.resolve(id, ConfirmationDecision::Approve));
    assert!(listener.pending().is_none());
    assert_eq!(count.load(Ordering::Acquire), 0);
}

#[tokio::test]
async fn rejected_request_can_be_confirmed_again_with_same_key() {
    let (_dir, listener) = fixture();
    let mut events = listener.api.host.subscribe();
    let count = Arc::new(AtomicUsize::new(0));
    let first = submit(&listener, "retry", count.clone());
    let id = next(&mut events).await;
    assert!(listener.resolve(id, ConfirmationDecision::Reject));
    assert_eq!(first.await.unwrap().unwrap()["status"], "rejected");
    let second = submit(&listener, "retry", count.clone());
    let retry_id = next(&mut events).await;
    assert_ne!(retry_id, id);
    assert!(listener.resolve(retry_id, ConfirmationDecision::Approve));
    assert_eq!(second.await.unwrap().unwrap()["status"], "queued");
    assert_eq!(count.load(Ordering::Acquire), 1);
}

#[tokio::test]
async fn saving_draft_delivers_only_save_decision() {
    let (_dir, listener) = fixture();
    let mut events = listener.api.host.subscribe();
    let api = listener.api.clone();
    let task = tokio::spawn(async move {
        confirm::request(
            &api,
            "messages.send",
            &json!({"requestId":"draft"}),
            async {
                let summary = ConfirmationSummary::Send {
                    from: "sender@example.test".into(),
                    to: vec!["recipient@example.test".into()],
                    cc: Vec::new(),
                    bcc: Vec::new(),
                    subject: "Frozen subject".into(),
                    body: "Frozen body".into(),
                    html: None,
                    attachments: Vec::new(),
                };
                Ok((summary, |decision, _| async move {
                    assert_eq!(decision, ConfirmationDecision::SaveDraft);
                    Ok(json!({"status":"saved_draft"}))
                }))
            },
        )
        .await
    });
    let id = next(&mut events).await;
    assert!(
        matches!(listener.pending().unwrap().summary, ConfirmationSummary::Send {body, ..} if body == "Frozen body")
    );
    assert!(listener.resolve(id, ConfirmationDecision::SaveDraft));
    assert_eq!(task.await.unwrap().unwrap()["status"], "saved_draft");
}
