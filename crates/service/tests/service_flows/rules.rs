use super::{account, folder, isolated_profile, message, request};
use mailbox_core::{ProtocolKind, SpecialUse};
use mailbox_service::rules;
use mailbox_storage::{BlobStore, MailboxStore};
use serde_json::json;
use uuid::Uuid;

#[test]
fn rule_sieve_uses_protocol_folder_and_preserves_local_only_rule() {
    let Some(paths) =
        isolated_profile("rules::rule_sieve_uses_protocol_folder_and_preserves_local_only_rule")
    else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "sieve@example.test", ProtocolKind::ImapSmtp);
    let archive = folder(&store, &owner, "Inbox/Archive", None, None);
    let save = |name, enabled, action| {
        rules::mail_rule_upsert(request(json!({
            "account_id": owner.id, "name": name, "priority": 5,
            "enabled": enabled, "match_kind": "all", "stop_after_match": true,
            "conditions": [{"field": "subject", "op": "contains", "value": name}],
            "actions": [action]
        })))
        .unwrap();
    };
    save(
        "Invoices",
        true,
        json!({"kind": "move_to_folder", "argument": archive.id}),
    );
    save("Local", true, json!({"kind": "skip_notification"}));
    save("Disabled", false, json!({"kind": "mark_read"}));
    let report = rules::sieve_compile(request(json!({"account_id": owner.id}))).unwrap();
    assert_eq!(report.rule_count, 1);
    assert_eq!(report.local_only_rules, ["Local"]);
    assert!(report.script.contains("Invoices"));
    assert!(report.script.contains(r#"fileinto "Inbox/Archive""#));
    assert!(!report.script.contains(&archive.id.to_string()));
    assert!(!report.script.contains("Disabled"));
}

#[test]
fn rule_targets_and_vacation_dedup_are_account_scoped() {
    let Some(paths) = isolated_profile("rules::rule_targets_and_vacation_dedup_are_account_scoped")
    else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "forward@example.test", ProtocolKind::ImapSmtp);
    let other = account(&store, "vacation@example.test", ProtocolKind::ImapSmtp);
    let save = |id, status, keep_copy| {
        rules::forward_target_upsert(request(json!({
            "id": id, "account_id": owner.id, "address": " Target@Example.test ",
            "status": status, "keep_copy": keep_copy
        })))
    };
    assert!(save(None::<&str>, "unsupported", false).is_err());
    let pending = save(None, "pending", false).unwrap();
    assert_eq!(pending.address, "target@example.test");
    assert_eq!(pending.status, "pending");
    save(Some(pending.id.as_str()), "verified", true).unwrap();
    let targets = |id| rules::forward_target_list(request(json!({"account_id": id}))).unwrap();
    assert!(targets(other.id).is_empty());
    let active = targets(owner.id);
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].id, pending.id);
    assert_eq!(active[0].status, "verified");
    assert!(active[0].keep_copy);
    assert!(rules::forward_target_delete(request(json!({"id": pending.id}))).unwrap());
    assert!(targets(owner.id).is_empty());

    let vacation = |id, recipient, active, now| {
        rules::vacation_check(request(json!({
            "account_id": id, "recipient": recipient, "active": active,
            "now_epoch_secs": now, "dedup_window_secs": 30
        })))
        .unwrap()
    };
    assert!(!vacation(owner.id, "target@example.test", false, 100));
    assert!(vacation(owner.id, " Target@Example.test ", true, 100));
    assert!(!vacation(owner.id, "target@example.test", true, 129));
    assert!(vacation(other.id, "target@example.test", true, 129));
    assert!(vacation(owner.id, "target@example.test", true, 130));
}

#[tokio::test]
async fn relay_commands_reject_a_source_owned_by_another_account() {
    let Some(paths) =
        isolated_profile("rules::relay_commands_reject_a_source_owned_by_another_account")
    else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "source@example.test", ProtocolKind::ImapSmtp);
    let other = account(&store, "other@example.test", ProtocolKind::ImapSmtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let source = message(&store, &inbox, "Synthetic relay source", 100);
    let vacation = |owner: Uuid| {
        rules::vacation_reply_send(request(json!({
            "account_id": owner, "message_id": source, "active": false,
            "vacation_body": "Out of office", "now_epoch_secs": 100,
        })))
    };
    let forward = |owner: Uuid| {
        rules::rule_forward_send(request(json!({
            "account_id": owner, "message_id": source, "target": "sender@example.test",
            "max_hops": 0,
        })))
    };
    assert!(!vacation(owner.id).await.unwrap().sent);
    assert!(!forward(owner.id).await.unwrap().sent);
    assert!(
        matches!(vacation(other.id).await, Err(error) if error == "RELAY_SOURCE_ACCOUNT_MISMATCH")
    );
    assert!(
        matches!(forward(other.id).await, Err(error) if error == "RELAY_SOURCE_ACCOUNT_MISMATCH")
    );
}

#[tokio::test]
async fn vacation_skips_automatic_mail_without_consuming_the_reply_window() {
    let Some(paths) =
        isolated_profile("rules::vacation_skips_automatic_mail_without_consuming_the_reply_window")
    else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "vacation-loop@example.test", ProtocolKind::ImapSmtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let source = message(&store, &inbox, "Automatic message", 100);
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    let body = blobs
        .put_message_body(
            source,
            b"From: sender@example.test\r\nAuto-Submitted: auto-replied\r\n\r\nFixture auto-reply",
        )
        .unwrap();
    store.set_message_body_ref(source, &body).unwrap();
    assert!(store.account_server_config(owner.id).unwrap().is_none());
    let result = rules::vacation_reply_send(request(json!({
        "account_id": owner.id, "message_id": source, "active": true,
        "vacation_body": "Out of office", "now_epoch_secs": 100,
    })))
    .await
    .unwrap();
    assert!(!result.sent);
    assert_eq!(result.reason, "SkippedSystemMail");
    assert!(
        rules::vacation_check(request(json!({
            "account_id": owner.id, "recipient": "sender@example.test",
            "active": true, "now_epoch_secs": 101,
        })))
        .unwrap()
    );
}

#[tokio::test]
async fn rule_preview_leaves_mail_untouched_and_apply_changes_only_matches() {
    let Some(paths) = isolated_profile(
        "rules::rule_preview_leaves_mail_untouched_and_apply_changes_only_matches",
    ) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "rules@example.test", ProtocolKind::Pop3Smtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let matched = message(&store, &inbox, "Delivery pickup slot", 13);
    let unmatched = message(&store, &inbox, "Other discussion", 14);
    let created = rules::mail_rule_upsert(request(json!({
        "account_id": owner.id, "name": "Classify delivery", "priority": 5,
        "enabled": true, "match_kind": "all", "stop_after_match": true,
        "conditions": [{"field": "subject", "op": "contains", "value": "pickup"}],
        "actions": [{"kind": "add_label", "argument": "Actionable"}, {"kind": "mark_read"}]
    })))
    .unwrap();
    let list = || rules::mail_rule_list(request(json!({"account_id": owner.id})));
    assert_eq!(list().await.unwrap()[0].id, created.id);
    let full_preview = rules::rules_preview_details(request(json!({"message_id": matched})))
        .await
        .unwrap();
    assert!(!full_preview.mail_headers_available);
    assert_eq!(full_preview.steps[0].name, "Classify delivery");
    assert_eq!(full_preview.actions.len(), 2);
    assert_eq!(full_preview.actions[0].argument, "Actionable");
    let other_preview = rules::rules_preview(request(json!({"message_id": unmatched}))).unwrap();
    assert!(other_preview.is_empty());
    assert!(store.message_labels(matched).unwrap().is_empty());
    assert!(!store.message_envelope(matched).unwrap().seen);

    let apply = || {
        rules::rules_apply_inbox_recent(request(json!({
            "account_id": owner.id, "limit": 20
        })))
    };
    assert_eq!(apply().await.unwrap().applied, 1);
    assert!(store.message_envelope(matched).unwrap().seen);
    assert_eq!(store.message_labels(matched).unwrap(), ["Actionable"]);
    assert!(!store.message_envelope(unmatched).unwrap().seen);
    assert!(store.message_labels(unmatched).unwrap().is_empty());
    assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());
    assert!(rules::mail_rule_delete(request(json!({"id": created.id}))).unwrap());
    assert!(list().await.unwrap().is_empty());
}
