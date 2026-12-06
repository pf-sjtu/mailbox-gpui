use super::{account, folder, isolated_profile, request};
use mailbox_core::{AppConfig, ProtocolKind, SpecialUse};
use mailbox_service::{account as accounts, message as mail};
use mailbox_storage::MailboxStore;
use serde_json::json;
use uuid::Uuid;

#[tokio::test]
async fn scheduled_draft_is_immutable_until_cancelled_and_recovers_attachment() {
    let Some(paths) = isolated_profile(
        "compose::scheduled_draft_is_immutable_until_cancelled_and_recovers_attachment",
    ) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "compose@example.test", ProtocolKind::ImapSmtp);
    folder(&store, &owner, "Drafts", Some(SpecialUse::Drafts), None);
    let identity = accounts::identity_upsert(request(json!({
        "account_id": owner.id, "display_name": "Fixture Sender", "email": owner.email,
        "is_default": true
    })))
    .unwrap();
    let identities = accounts::identity_list(request(json!({"account_id": owner.id})))
        .await
        .unwrap();
    assert_eq!(identities[0].identity_id, identity.identity_id);
    let mut draft = json!({
        "account_id": owner.id, "identity_id": identity.identity_id, "apply_signature": false,
        "to": [{"address": "recipient@example.test"}], "subject": "Fixture subject",
        "text_body": "Editable fixture\n\n> source",
        "compose_edit": {"version": 1, "include_quoted_text": true, "quoted_suffix": "\n\n> source"},
        "attachments": [{"filename": "example.txt", "mime_type": "text/plain", "content_base64": "Zml4dHVyZQ=="}]
    });
    let saved = mail::compose_save_draft(request(draft.clone())).unwrap();
    let editable_id = Uuid::parse_str(&saved.draft_message_id).unwrap();
    let editable = mail::compose_resume_draft(owner.id, editable_id, Some(false))
        .await
        .unwrap();
    assert_eq!(editable.draft.body, "Editable fixture\n\n> source");
    assert_eq!(editable.compose_edit.unwrap().quoted_suffix, "\n\n> source");
    assert_eq!(editable.draft.attachments[0].filename, "example.txt");

    let now = chrono::Utc::now().timestamp();
    draft["draft_message_id"] = json!(saved.draft_message_id);
    draft["scheduled_at_epoch_secs"] = json!(now + 3_600);
    let planned = mail::compose_schedule(request(draft.clone())).unwrap();
    let scheduled_id = Uuid::parse_str(&planned.scheduled_send_id).unwrap();
    let scheduled_draft = Uuid::parse_str(&planned.draft_message_id).unwrap();
    assert!(
        mail::compose_resume_draft(owner.id, scheduled_draft, Some(false))
            .await
            .is_err()
    );
    assert!(
        mail::compose_outbox_cancelled_draft(owner.id, scheduled_id, Some(false))
            .await
            .is_err()
    );
    let queue = mail::compose_outbox_list(owner.id).await.unwrap();
    let entry = queue
        .iter()
        .find(|entry| entry.id == planned.scheduled_send_id)
        .unwrap();
    assert_eq!(entry.subject.as_deref(), Some("Fixture subject"));
    assert_eq!(entry.epoch, now + 3_600);
    mail::compose_outbox_reschedule(owner.id, scheduled_id, now + 7_200)
        .await
        .unwrap();
    let scheduled = mail::compose_list_scheduled(request(json!({"account_id": owner.id}))).unwrap();
    assert_eq!(scheduled[0].scheduled_at_epoch_secs, now + 7_200);
    let cancelled =
        mail::compose_cancel_scheduled(request(json!({"scheduled_send_id": scheduled_id})))
            .unwrap();
    assert_eq!(cancelled.status, "cancelled");
    let restored = mail::compose_outbox_cancelled_draft(owner.id, scheduled_id, Some(false))
        .await
        .unwrap();
    assert_eq!(restored.body, "Editable fixture\n\n> source");
    assert_eq!(restored.attachments[0].filename, "example.txt");
    assert!(
        mail::compose_outbox_reschedule(owner.id, scheduled_id, now + 10_000)
            .await
            .is_err()
    );

    let mut config = AppConfig::default();
    config
        .account_policies
        .insert(owner.email, request(json!({"read_only": true})));
    config.save_to_paths(&paths).unwrap();
    let error = mail::compose_schedule(request(draft)).unwrap_err();
    assert!(error.contains("read-only"), "{error}");
    assert_eq!(store.list_scheduled_sends(owner.id).unwrap().len(), 1);
}
