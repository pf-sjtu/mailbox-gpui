use super::{account, folder, isolated_profile, message, request};
use mailbox_core::{OutboxOperationKind, ProtocolKind, SpecialUse};
use mailbox_service::folder as commands;
use mailbox_storage::MailboxStore;
use serde_json::json;

#[test]
fn sender_rules_and_spam_training_stay_scoped_and_not_junk_restores_message() {
    let Some(paths) = isolated_profile(
        "folders::sender_rules_and_spam_training_stay_scoped_and_not_junk_restores_message",
    ) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "owner@example.test", ProtocolKind::Pop3Smtp);
    let other = account(&store, "other@example.test", ProtocolKind::Pop3Smtp);
    let junk = folder(&store, &owner, "Junk", Some(SpecialUse::Junk), None);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let id = message(&store, &junk, "Recover message", 42);
    let block = commands::sender_filter_upsert(request(
        json!({"kind": "block", "scope": "domain", "pattern": " .MALWARE.example.test "}),
    ))
    .unwrap();
    assert_eq!(block.pattern, "malware.example.test");
    let result = commands::message_mark_not_junk(request(
        json!({"message_id": id, "target_folder_id": inbox.id, "whitelist_sender": true}),
    ))
    .unwrap();
    assert!(result.queued_sync_operation_id.is_none());
    assert_eq!(store.message_envelope(id).unwrap().folder_id, inbox.id);
    let filters = |account_id| {
        commands::sender_filter_list(request(json!({"account_id": account_id}))).unwrap()
    };
    let own = filters(owner.id);
    assert_eq!(own.len(), 2);
    assert!(
        own.iter()
            .any(|row| row.pattern == "sender@example.test" && row.kind == "allow")
    );
    assert_eq!(filters(other.id).len(), 1);
    assert!(commands::sender_filter_delete(request(json!({"id": block.id}))).unwrap());
    assert!(filters(other.id).is_empty());
    let classify = |account_id, text: &str| {
        commands::spam_bayes_classify(request(json!({"account_id": account_id, "text" : text})))
            .unwrap()
            .spam_probability
    };
    assert!(classify(owner.id, "casino jackpot").is_none());
    for (text, is_spam) in [
        ("casino jackpot bonus", true),
        ("budget meeting agenda", false),
    ] {
        commands::spam_bayes_train(request(
            json!({"account_id": owner.id, "text": text, "is_spam": is_spam}),
        ))
        .unwrap();
    }
    assert!(
        classify(owner.id, "casino jackpot bonus").unwrap()
            > classify(owner.id, "budget meeting agenda").unwrap()
    );
    assert!(classify(other.id, "casino jackpot bonus").is_none());
}

fn persist_slash_list(store: &MailboxStore, folders: [&mailbox_core::Folder; 4]) {
    let account_id = folders[0].account_id;
    let entries = folders.map(|folder| (folder.clone(), Some('/')));
    store
        .persist_imap_folder_discovery(account_id, &entries)
        .unwrap();
}

#[tokio::test]
async fn folder_commands_keep_descendant_paths_and_outbox_intents_consistent() {
    let Some(paths) = isolated_profile(
        "folders::folder_commands_keep_descendant_paths_and_outbox_intents_consistent",
    ) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "folders@example.test", ProtocolKind::ImapSmtp);
    let other = account(&store, "different@example.test", ProtocolKind::ImapSmtp);
    let parent = folder(&store, &owner, "Projects", None, None);
    let child = folder(&store, &owner, "Child", None, Some(&parent));
    let target = folder(&store, &owner, "Archive target", None, None);
    let wrong = folder(&store, &other, "Foreign", None, None);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    persist_slash_list(&store, [&parent, &child, &target, &inbox]);
    message(&store, &child, "Unread fixture", 21);

    let rejected = commands::folder_rename(request(json!({
        "folder_id": inbox.id, "new_name": "Unexpected", "separator": "/"
    })))
    .unwrap_err();
    assert!(rejected.contains("不可重命名"));
    let renamed = commands::folder_rename(request(json!({
        "folder_id": parent.id, "new_name": "Work", "separator": "/"
    })))
    .unwrap();
    assert!(renamed.queued_sync_operation_id.is_some());
    assert_eq!(store.folder_by_id(child.id).unwrap().path, "Work/Child");
    let move_to = |parent_id| {
        commands::folder_move(request(json!({
            "folder_id": parent.id, "new_parent_id": parent_id, "separator": "/"
        })))
    };
    assert!(move_to(wrong.id).is_err());
    assert_eq!(store.folder_by_id(child.id).unwrap().path, "Work/Child");
    assert!(
        move_to(target.id)
            .unwrap()
            .queued_sync_operation_id
            .is_some()
    );
    assert_eq!(
        store.folder_by_id(child.id).unwrap().path,
        "Archive target/Work/Child"
    );

    commands::folder_set_subscription(request(json!({
        "folder_id": child.id, "subscribed": false
    })))
    .unwrap();
    commands::folder_set_color(request(json!({
        "folder_id": child.id, "color": "#336699"
    })))
    .unwrap();
    commands::folder_set_special_use(request(json!({
        "folder_id": child.id, "special_use": "archive"
    })))
    .unwrap();
    let listed = commands::folder_list(request(json!({"account_id": owner.id})))
        .await
        .unwrap();
    let listed_child = listed
        .iter()
        .find(|row| row.folder_id == child.id.to_string())
        .unwrap();
    assert!(!listed_child.subscribed);
    assert_eq!(listed_child.special_use.as_deref(), Some("archive"));
    assert_eq!(
        store
            .folder_local_meta(child.id)
            .unwrap()
            .unwrap()
            .color
            .as_deref(),
        Some("#336699")
    );
    let counts = commands::folder_unread_counts(request(json!({"account_id": owner.id})))
        .await
        .unwrap();
    assert_eq!(
        counts
            .iter()
            .find(|row| row.folder_id == child.id.to_string())
            .unwrap()
            .unread,
        1
    );
    let kinds: Vec<_> = store
        .list_pending_outbox_operations(10)
        .unwrap()
        .into_iter()
        .map(|op| op.kind)
        .collect();
    assert_eq!(
        kinds,
        [
            OutboxOperationKind::RenameFolder,
            OutboxOperationKind::RenameFolder,
            OutboxOperationKind::SetFolderSubscription
        ]
    );
}

#[tokio::test]
async fn saved_search_updates_same_id_and_deletes_only_requested_view() {
    let Some(paths) =
        isolated_profile("folders::saved_search_updates_same_id_and_deletes_only_requested_view")
    else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "searches@example.test", ProtocolKind::ImapSmtp);
    let first = commands::saved_search_upsert(request(json!({
        "account_id": owner.id, "name": "Unread", "query": "is:unread", "sort_order": 10
    })))
    .unwrap();
    let shared = commands::saved_search_upsert(request(json!({
        "name": "Shared search", "query": "has:attachment", "sort_order": 20
    })))
    .unwrap();
    let changed = commands::saved_search_upsert(request(json!({
        "id": first.id, "account_id": owner.id, "name": "Flagged",
        "query": "is:flagged", "sort_order": 30
    })))
    .unwrap();
    assert_eq!(changed.id, first.id);
    let list = commands::saved_search_list().await.unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].id, shared.id);
    assert_eq!(list[1].query, "is:flagged");
    assert!(commands::saved_search_delete(request(json!({"id": first.id}))).unwrap());
    assert!(!commands::saved_search_delete(request(json!({"id": first.id}))).unwrap());
    assert_eq!(
        commands::saved_search_list().await.unwrap()[0].id,
        shared.id
    );
}
