use super::{account, folder, isolated_profile, request};
use mailbox_core::{ProtocolKind, ScheduledSendStatus, SpecialUse};
use mailbox_service::{account as accounts, message as mail};
use mailbox_storage::{BlobStore, MailboxStore};
use serde_json::json;
use uuid::Uuid;

#[tokio::test]
async fn outbox_previews_use_frozen_content_and_skip_a_missing_blob() {
    let Some(paths) = isolated_profile(concat!(
        "b5b_outbox::",
        "outbox_previews_use_frozen_content_and_skip_a_missing_blob"
    )) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    let owner = account(&store, "sender@example.test", ProtocolKind::ImapSmtp);
    let other = account(&store, "other@example.test", ProtocolKind::ImapSmtp);
    folder(&store, &owner, "Drafts", Some(SpecialUse::Drafts), None);
    let identity = accounts::identity_upsert(request(json!({
        "account_id": owner.id, "display_name": "Fixture Sender", "email": owner.email,
        "is_default": true
    })))
    .unwrap();
    let body = "中".repeat(1600);
    let schedule = |subject: &str| {
        mail::compose_schedule(request(json!({
            "account_id": owner.id, "identity_id": identity.identity_id, "apply_signature": false,
            "to": [{"address": "to@example.test", "display_name": "Primary"}],
            "cc": [{"address": "cc@example.test"}], "bcc": [{"address": "bcc@example.test"}],
            "subject": subject, "text_body": body,
            "scheduled_at_epoch_secs": chrono::Utc::now().timestamp() + 3600
        })))
        .unwrap()
    };
    let healthy = schedule("Healthy snapshot");
    let missing = schedule("Unavailable snapshot");
    let entries = mail::active_outbox_list(owner.id).await.unwrap();
    let missing_entry = entries
        .iter()
        .find(|entry| entry.id == missing.scheduled_send_id)
        .unwrap();
    assert!(missing_entry.preview_snapshot_ref.is_none());
    let missing_draft = missing_entry.local_message_id.as_deref().unwrap();
    let missing_ref = store
        .message_body_ref(Uuid::parse_str(missing_draft).unwrap())
        .unwrap()
        .unwrap();
    std::fs::remove_file(blobs.root().join(missing_ref)).unwrap();

    let previews = mail::outbox_draft_previews(owner.id).await.unwrap();
    assert_eq!(previews.len(), 1);
    let preview = &previews[&healthy.scheduled_send_id];
    assert_eq!(preview.subject, "Healthy snapshot");
    assert_eq!(preview.body, "中".repeat(1500));
    assert_eq!(
        preview.recipients,
        "Primary <to@example.test>, cc@example.test, bcc@example.test"
    );
    assert!(
        mail::outbox_draft_previews(other.id)
            .await
            .unwrap()
            .is_empty()
    );
    let active = mail::active_outbox_list(owner.id).await.unwrap();
    let scheduled = active
        .iter()
        .filter(|entry| entry.kind == "schedule")
        .collect::<Vec<_>>();
    assert_eq!(scheduled.len(), 2);
    for planned in [&healthy, &missing] {
        assert!(
            scheduled
                .iter()
                .any(|entry| entry.id == planned.scheduled_send_id)
        );
    }
    assert_eq!(
        store
            .scheduled_send(Uuid::parse_str(&healthy.scheduled_send_id).unwrap())
            .unwrap()
            .status,
        ScheduledSendStatus::Pending
    );
}

#[tokio::test]
async fn writeback_review_controls_keep_account_and_terminal_state_boundaries() {
    let Some(paths) = isolated_profile(concat!(
        "b5b_outbox::",
        "writeback_review_controls_keep_account_and_terminal_state_boundaries"
    )) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "owner@example.test", ProtocolKind::ImapSmtp);
    let other = account(&store, "other@example.test", ProtocolKind::ImapSmtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    store
        .persist_imap_folder_discovery(owner.id, &[(inbox, Some('/'))])
        .unwrap();
    let creation = mailbox_service::folder::folder_create(request(json!({
        "account_id": owner.id, "parent_path": "", "name": "Pending remote folder",
        "separator": "/", "local_only": false
    })))
    .unwrap();
    let id = Uuid::parse_str(&creation.queued_sync_operation_id.unwrap()).unwrap();
    store
        .require_outbox_operation_remote_verification(id, r#"{"code":"UNKNOWN"}"#)
        .unwrap();
    let expected_id = id.to_string();
    let control = mail::OutboxControl::Discard;
    assert!(
        mail::control_sync_outbox(other.id, id, control)
            .await
            .is_err()
    );
    assert!(mail::active_outbox_list(other.id).await.unwrap().is_empty());
    let active = mail::active_outbox_list(owner.id).await.unwrap();
    assert!(active.iter().any(|entry| entry.id == expected_id));
    assert!(
        mail::outbox_draft_previews(owner.id)
            .await
            .unwrap()
            .is_empty()
    );

    mail::control_sync_outbox(owner.id, id, control)
        .await
        .unwrap();
    let active = mail::active_outbox_list(owner.id).await.unwrap();
    assert!(active.iter().all(|entry| entry.id != expected_id));
    assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());
    assert!(
        store
            .list_folders(owner.id)
            .unwrap()
            .iter()
            .any(|item| { item.name == "Pending remote folder" })
    );
}
