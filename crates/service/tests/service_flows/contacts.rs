use super::{account, folder, isolated_profile, message, request};
use mailbox_core::{ProtocolKind, SpecialUse};
use mailbox_service::{contacts, task};
use mailbox_storage::MailboxStore;
use serde_json::json;
use uuid::Uuid;

#[test]
fn recipient_autocomplete_reads_new_profile() {
    let Some(paths) = isolated_profile("contacts::recipient_autocomplete_reads_new_profile") else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "contacts@example.test", ProtocolKind::ImapSmtp);
    let imported = contacts::contact_vcard_import(request(json!({
        "account_id": owner.id,
        "vcard": "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Project Contact\r\nEMAIL:project@example.test\r\nEND:VCARD\r\n"
    })))
    .unwrap();
    let complete = |query: &str| {
        contacts::recipient_autocomplete(request(json!({"account_id": owner.id, "query": query})))
            .unwrap()
    };
    let suggestions = complete(" proj ");
    assert_eq!(suggestions.len(), 1);
    assert_eq!(suggestions[0].address, "project@example.test");
    assert_eq!(
        suggestions[0].contact_id.as_ref(),
        imported.imported_ids.first()
    );
    assert!(!suggestions[0].unsaved);

    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    message(&store, &inbox, "Sender history", 42);
    store
        .record_recipient_history(
            owner.id,
            &[mailbox_core::EmailAddress {
                display_name: Some("Sent recently".to_owned()),
                address: "recent@example.test".to_owned(),
            }],
        )
        .unwrap();
    let recent = complete("recent");
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].display_name.as_deref(), Some("Sent recently"));
    assert_eq!(recent[0].history_count, 1);

    let senders = complete("sender");
    assert_eq!(senders.len(), 1);
    assert_eq!(senders[0].address, "sender@example.test");
    assert!(senders[0].unsaved);
    assert_eq!(senders[0].history_count, 1);
}

#[test]
fn contacts_group_respects_soft_delete_and_import_undo_is_scoped() {
    let Some(paths) =
        isolated_profile("contacts::contacts_group_respects_soft_delete_and_import_undo_is_scoped")
    else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "contacts@example.test", ProtocolKind::ImapSmtp);
    let other = account(
        &store,
        "other-contacts@example.test",
        ProtocolKind::ImapSmtp,
    );
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let source = message(&store, &inbox, "Fixture sender", 12);
    let sender =
        contacts::contact_add_sender_from_message(request(json!({"message_id": source}))).unwrap();
    assert_eq!(sender.emails[0].address, "sender@example.test");
    let imported = contacts::contact_vcard_import(request(json!({
        "account_id": owner.id,
        "vcard": "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Project Contact\r\nEMAIL:project@example.test\r\nEND:VCARD\r\n"
    }))).unwrap();
    assert_eq!(imported.imported_count, 1);
    let imported_id = &imported.imported_ids[0];
    let group = contacts::contact_group_upsert(request(json!({
        "account_id": owner.id, "name": "Fixture team", "color": "#123456"
    })))
    .unwrap();
    let groups = contacts::contact_group_list(request(json!({"account_id": owner.id}))).unwrap();
    assert_eq!(groups[0].group_id, group.group_id);
    let members = contacts::contact_group_set_members(request(json!({
        "group_id": group.group_id, "contact_ids": [imported_id, sender.contact_id]
    })))
    .unwrap();
    assert_eq!(members.len(), 2);
    let expand = || {
        contacts::contact_group_expand(request(json!({
            "group_id": group.group_id, "confirmation_threshold": 1
        })))
        .unwrap()
    };
    assert!(expand().requires_confirmation);

    contacts::contact_delete(request(json!({"contact_id": sender.contact_id}))).unwrap();
    let active = contacts::contact_list(request(json!({"account_id": owner.id}))).unwrap();
    assert_eq!(active.len(), 1);
    assert_eq!(&active[0].contact_id, imported_id);
    let after_delete = expand();
    assert_eq!(after_delete.recipients[0].address, "project@example.test");
    assert_eq!(after_delete.skipped_deleted_count, 1);
    assert!(!after_delete.requires_confirmation);
    let restored =
        contacts::contact_restore(request(json!({"contact_id": sender.contact_id}))).unwrap();
    assert_eq!(restored.contact_id, sender.contact_id);
    assert_eq!(expand().recipients.len(), 2);
    let export =
        contacts::contact_vcard_export(request(json!({"contact_ids": [imported_id]}))).unwrap();
    assert!(export.vcard.contains("project@example.test"));
    let undo = |account_id| {
        contacts::contact_import_undo(request(json!({
            "account_id": account_id, "contact_ids": [imported_id]
        })))
        .unwrap()
    };
    assert_eq!(undo(other.id), 0);
    assert_eq!(undo(owner.id), 1);
    let remaining = contacts::contact_page(request(json!({
        "account_id": owner.id, "query": "", "offset": 0, "limit": 20
    })))
    .unwrap();
    assert_eq!(remaining[0].contact_id, sender.contact_id);
    contacts::contact_group_delete(request(json!({"group_id": group.group_id}))).unwrap();
    let groups = contacts::contact_group_list(request(json!({"account_id": owner.id}))).unwrap();
    assert!(groups.is_empty());
}

#[test]
fn task_from_message_keeps_source_through_completion_and_reopen() {
    let Some(paths) =
        isolated_profile("contacts::task_from_message_keeps_source_through_completion_and_reopen")
    else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "tasks@example.test", ProtocolKind::ImapSmtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let source = message(&store, &inbox, "Confirm pickup slot", 13);
    let created = task::task_from_message(request(json!({
        "message_id": source, "priority": "high", "due_at_epoch_secs": 1_900_000_000
    })))
    .unwrap();
    assert_eq!(created.title, "Confirm pickup slot");
    assert_eq!(
        created.source_message_id.as_deref(),
        Some(source.to_string().as_str())
    );
    let id = Uuid::parse_str(&created.task_id).unwrap();
    task::task_complete(request(
        json!({"task_id": id, "completed_at_epoch_secs": 1_899_999_999}),
    ))
    .unwrap();
    let tasks = |include_completed| {
        task::task_list(request(json!({
            "account_id": owner.id, "include_completed": include_completed
        })))
        .unwrap()
    };
    assert!(tasks(false).is_empty());
    assert_eq!(tasks(true)[0].completed_at_epoch_secs, Some(1_899_999_999));
    let linked = task::task_source(request(json!({"task_id": id}))).unwrap();
    assert_eq!(linked.message_id, source.to_string());
    task::task_reopen(request(json!({"task_id": id}))).unwrap();
    let reopened = tasks(false);
    assert_eq!(reopened[0].task_id, created.task_id);
    assert!(reopened[0].completed_at_epoch_secs.is_none());
}
