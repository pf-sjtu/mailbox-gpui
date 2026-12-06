use super::{account, folder, isolated_profile, message, request};
use mailbox_core::{ProtocolKind, SpecialUse};
use mailbox_service::rules;
use mailbox_storage::{BlobStore, MailboxStore};
use serde_json::json;

#[tokio::test]
async fn selected_header_rule_is_owner_scoped_and_copy_is_idempotent() {
    let Some(paths) = isolated_profile(concat!(
        "b5b_rules::",
        "selected_header_rule_is_owner_scoped_and_copy_is_idempotent"
    )) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    let owner = account(&store, "rules-owner@example.test", ProtocolKind::ImapSmtp);
    let other = account(&store, "other-rules@example.test", ProtocolKind::ImapSmtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let archive = folder(&store, &owner, "Cases", None, None);
    let message_id = message(&store, &inbox, "Account alert", 200);
    let uncached = message(&store, &inbox, "Account alert without headers", 201);
    let source = b"From: sender@example.test\r\nTo: alerts@example.test\r\n\r\nFixture alert";
    let reference = blobs.put_message_body(message_id, source).unwrap();
    store.set_message_body_ref(message_id, &reference).unwrap();
    let selected = rules::mail_rule_upsert(request(json!({
        "account_id": owner.id, "name": "Keep alert copy", "priority": 1,
        "enabled": true, "match_kind": "all", "stop_after_match": true,
        "conditions": [{"field": "to", "op": "contains", "value": "alerts@example.test"}],
        "actions": [{"kind": "copy_to_folder", "argument": archive.id}, {"kind": "flag"}]
    })))
    .unwrap();
    rules::mail_rule_upsert(request(json!({
        "account_id": owner.id, "name": "Mark alerts read", "priority": 2,
        "enabled": true, "match_kind": "all", "stop_after_match": false,
        "conditions": [{"field": "subject", "op": "contains", "value": "alert"}],
        "actions": [{"kind": "mark_read"}]
    })))
    .unwrap();

    let preview = rules::rules_preview_details(request(json!({"message_id": message_id})))
        .await
        .unwrap();
    assert!(preview.mail_headers_available);
    assert_eq!(preview.actions[0].kind, "copy_to_folder");
    assert_eq!(preview.actions[0].argument, archive.id.to_string());
    assert!(preview.steps[0].stops_after_match);
    assert!(!store.message_envelope(message_id).unwrap().flagged);
    let apply = |account_id| {
        rules::rule_apply_inbox_recent(request(json!({"account_id": account_id})), &selected.id)
    };
    let Err(error) = apply(other.id).await else {
        panic!("another account must not apply this rule");
    };
    assert_eq!(error, "RULE_MISSING_OR_DISABLED");
    assert_eq!(apply(owner.id).await.unwrap().applied, 1);
    assert_eq!(apply(owner.id).await.unwrap().applied, 0);
    let copies = store
        .list_message_envelopes_by_folder(archive.id, 10, 0)
        .unwrap();
    assert_eq!(copies.len(), 1);
    assert_ne!(copies[0].id, message_id);
    assert_eq!(copies[0].subject, "Account alert");
    assert_eq!(
        store.message_envelope(message_id).unwrap().folder_id,
        inbox.id
    );
    assert!(store.message_envelope(message_id).unwrap().flagged);
    assert!(!store.message_envelope(message_id).unwrap().seen);
    assert!(!store.message_envelope(uncached).unwrap().flagged);
}
