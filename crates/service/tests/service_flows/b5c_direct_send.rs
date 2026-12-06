use super::{Deliveries, deliver, setup};
use crate::{folder, isolated_profile, request};
use axum::{
    Router,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
};
use mailbox_core::{ScheduledSendStatus, SpecialUse};
use mailbox_service::{account, message};
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Default)]
struct Remote {
    accepted_mime: Deliveries,
    ambiguous: Arc<AtomicBool>,
}

async fn send(State(remote): State<Remote>, headers: HeaderMap, xml: String) -> Response {
    let result = deliver(State(remote.accepted_mime), headers, xml).await;
    if result.status().is_success() && remote.ambiguous.load(Ordering::Acquire) {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    result
}

#[tokio::test]
async fn ews_compose_reuses_unacknowledged_receipts_and_quarantines_uncertain_delivery() {
    let Some(paths) = isolated_profile(concat!(
        "b5c_rules::b5c_direct_send::",
        "ews_compose_reuses_unacknowledged_receipts_and_quarantines_uncertain_delivery"
    )) else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (store, owner) = setup(&paths, listener.local_addr().unwrap(), "manual");
    let identity = account::identity_upsert(request(json!({
        "account_id":owner.id,"display_name":"Fixture","email":owner.email,"is_default":true
    })))
    .unwrap();
    let remote = Remote::default();
    let router = Router::new()
        .route("/EWS/Exchange.asmx", post(send))
        .with_state(remote.clone());
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        axum::serve(listener, router)
            .with_graceful_shutdown(async {
                let _ = stopped.await;
            })
            .await
            .unwrap();
    });
    let submit = |subject| {
        message::compose_send(request(json!({
            "account_id":owner.id, "identity_id":identity.identity_id, "apply_signature":false,
            "to":[{"address":"receiver@example.test"}], "subject":subject,
            "text_body":"Confirmed fixture body", "attachments":[]
        })))
    };

    let first = submit("Confirmed fixture").await.unwrap();
    assert!(first.sent_copy_error.is_none());
    let receipt = first.receipt_id.unwrap();
    let duplicate = submit("Confirmed fixture").await.unwrap();
    assert_eq!(duplicate.message_id, first.message_id);
    assert_eq!(duplicate.receipt_id.as_deref(), Some(receipt.as_str()));
    assert_eq!(remote.accepted_mime.lock().unwrap().len(), 1);

    message::compose_ack_send_receipt(&receipt).unwrap();
    let later = submit("Confirmed fixture").await.unwrap();
    assert_ne!(later.message_id, first.message_id);
    assert_ne!(later.receipt_id.as_deref(), Some(receipt.as_str()));
    assert_eq!(remote.accepted_mime.lock().unwrap().len(), 2);

    remote.ambiguous.store(true, Ordering::Release);
    for _ in 0..2 {
        let outcome = submit("Uncertain fixture").await;
        assert!(matches!(outcome, Err(error) if error.contains("COMPOSE_OUTCOME_UNKNOWN")));
    }
    let pending = store.active_compose_outbox_entries(owner.id).unwrap();
    {
        let deliveries = remote.accepted_mime.lock().unwrap();
        assert_eq!(deliveries.len(), 3);
        let actual = mail_parser::MessageParser::default()
            .parse(&deliveries[2])
            .unwrap();
        assert_eq!(actual.subject(), Some("Uncertain fixture"));
        assert_eq!(
            actual.body_text(0).unwrap().trim(),
            "Confirmed fixture body"
        );
        let wire_id = actual.message_id().unwrap();
        assert!(pending.iter().any(|entry| {
            entry.status == "needs_verification"
                && entry
                    .message_id
                    .as_deref()
                    .is_some_and(|id| id.trim_matches(['<', '>']) == wire_id)
        }));
    }
    stop.send(()).unwrap();
    server.await.unwrap();
}

#[tokio::test]
async fn ews_undo_send_restores_exact_draft_and_never_calls_remote() {
    let Some(paths) = isolated_profile(concat!(
        "b5c_rules::b5c_direct_send::",
        "ews_undo_send_restores_exact_draft_and_never_calls_remote"
    )) else {
        return;
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (store, owner) = setup(&paths, listener.local_addr().unwrap(), "manual");
    let drafts = folder(&store, &owner, "Drafts", Some(SpecialUse::Drafts), None);
    let identity = account::identity_upsert(request(json!({
        "account_id":owner.id,"display_name":"Fixture","email":owner.email,"is_default":true
    })))
    .unwrap();
    let submit = |grace_secs| {
        message::compose_send_with_undo(request(json!({
            "account_id": owner.id, "identity_id": identity.identity_id, "apply_signature": false,
            "to": [{"address":"receiver@example.test"}], "subject": "Undo fixture",
            "text_body":"Frozen original text", "grace_secs":grace_secs,
            "attachments":[{
                "filename":"proof.txt","mime_type":"text/plain","content_base64":"cHJvb2Y="
            }]
        })))
    };
    assert!(matches!(submit(0), Err(error) if error.contains("UNDO_SEND_GRACE_OUT_OF_RANGE")));
    assert!(
        store
            .list_message_envelopes_by_folder(drafts.id, 10, 0)
            .unwrap()
            .is_empty()
    );
    let receipt = submit(120).unwrap();
    let entry = uuid::Uuid::parse_str(&receipt.scheduled_send_id).unwrap();
    let draft_id = uuid::Uuid::parse_str(&receipt.draft_message_id).unwrap();
    let scheduled = store.scheduled_send(entry).unwrap();
    assert_eq!(scheduled.status, ScheduledSendStatus::Pending);
    assert_eq!(scheduled.draft_message_id, draft_id);
    assert_eq!(
        scheduled.scheduled_at_epoch_secs,
        receipt.scheduled_at_epoch_secs
    );

    let restore = |account_id| message::compose_outbox_cancelled_draft(account_id, entry, None);
    assert!(
        matches!(restore(owner.id).await, Err(error) if error.contains("OUTBOX_DRAFT_UNAVAILABLE"))
    );
    let cancel = || message::compose_cancel_scheduled(request(json!({"scheduled_send_id":entry})));
    assert_eq!(cancel().unwrap().status, "cancelled");
    assert!(matches!(cancel(), Err(error) if error.contains("SCHEDULED_SEND_NOT_CANCELLABLE")));
    assert!(
        matches!(restore(uuid::Uuid::new_v4()).await, Err(error) if error.contains("OUTBOX_DRAFT_UNAVAILABLE"))
    );

    let restored = restore(owner.id).await.unwrap();
    assert_eq!(restored.draft_message_id, draft_id);
    assert_eq!(restored.subject, "Undo fixture");
    assert_eq!(restored.body.trim(), "Frozen original text");
    assert_eq!(restored.to[0].address, "receiver@example.test");
    let attachment = serde_json::to_value(&restored.attachments[0]).unwrap();
    assert_eq!(attachment["filename"], "proof.txt");
    assert_eq!(attachment["content_base64"], "cHJvb2Y=");
    assert!(
        store
            .list_due_scheduled_sends(receipt.scheduled_at_epoch_secs + 1, 10)
            .unwrap()
            .is_empty()
    );
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(50), listener.accept())
            .await
            .is_err()
    );
}
