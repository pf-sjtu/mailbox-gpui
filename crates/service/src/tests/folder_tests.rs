use super::*;

#[test]
fn folder_create_and_rename_use_list_delimiters_and_preserve_literal_punctuation() {
    let store = MailboxStore::open(":memory:").unwrap();
    let account = account_for_test("list-hierarchy@example.test");
    let config = AppConfig::default();
    store.insert_account(&account).unwrap();
    let parent = custom_folder_for_test(account.id, "Projects/");
    store.insert_folder(&parent).unwrap();
    let create = || FolderCreateRequestDto {
        account_id: account.id.to_string(),
        parent_path: parent.path.clone(),
        name: "Reports/2024".to_owned(),
        separator: "/".to_owned(),
        special_use: None,
        local_only: false,
    };
    assert_eq!(
        folder_create_with_store(&store, &config, create()).unwrap_err(),
        "IMAP_FOLDER_HIERARCHY_SYNC_REQUIRED"
    );
    store
        .persist_imap_folder_discovery(account.id, &[(parent.clone(), Some('.'))])
        .unwrap();
    let created = folder_create_with_store(&store, &config, create()).unwrap();
    let id: Uuid = created.folder_id.parse().unwrap();
    let row = store.folder_by_id(id).unwrap();
    assert_eq!(row.path, "Projects/.Reports/2024");
    assert_eq!(row.name, "Reports/2024");
    assert_eq!(row.parent_id, Some(parent.id));
    let renamed = folder_rename_with_store(
        &store,
        &config,
        FolderRenameRequestDto {
            folder_id: created.folder_id,
            new_name: "Reports/2025".to_owned(),
            separator: "/".to_owned(),
        },
    )
    .unwrap();
    let row = store.folder_by_id(id).unwrap();
    assert_eq!(row.path, "Projects/.Reports/2025");
    assert_eq!(row.name, "Reports/2025");
    let operations = store.list_pending_outbox_operations(10).unwrap();
    let id = renamed.queued_sync_operation_id.unwrap();
    let op = operations
        .iter()
        .find(|item| item.id.to_string() == id)
        .unwrap();
    let payload: serde_json::Value = serde_json::from_str(&op.payload_json).unwrap();
    assert_eq!(payload["from"], "Projects/.Reports/2024");
    assert_eq!(payload["to"], "Projects/.Reports/2025");
}

#[test]
fn folder_set_subscription_enqueues_imap_outbox() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("user@example.com");
    store.insert_account(&account).expect("account inserts");
    let folder = custom_folder_for_test(account.id, "Lists");
    store.insert_folder(&folder).expect("folder inserts");

    folder_set_subscription_with_store(&store, &AppConfig::default(), folder.id, false)
        .expect("unsubscribe queues");
    let pending = store
        .list_pending_outbox_operations(10)
        .expect("pending lists");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].kind, OutboxOperationKind::SetFolderSubscription);
    assert!(pending[0].payload_json.contains("\"subscribed\":false"));
}

#[test]
fn folder_set_subscription_blocks_read_only_without_local_or_outbox_change() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("readonly@example.com");
    store.insert_account(&account).expect("account inserts");
    let folder = custom_folder_for_test(account.id, "Lists");
    store.insert_folder(&folder).expect("folder inserts");
    let config = read_only_policy_config(&account.email);

    let error =
        folder_set_subscription_with_store(&store, &config, folder.id, false).expect_err("blocked");
    assert!(error.contains("read-only"), "{error}");
    assert!(
        store
            .folder_by_id(folder.id)
            .expect("folder reads")
            .subscribed
    );
    assert!(
        store
            .list_pending_outbox_operations(10)
            .expect("pending lists")
            .is_empty()
    );
}

#[test]
fn folder_create_blocks_read_only_without_local_folder_or_outbox() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("readonly@example.com");
    store.insert_account(&account).expect("account inserts");
    let config = read_only_policy_config(&account.email);

    let error = folder_create_with_store(
        &store,
        &config,
        FolderCreateRequestDto {
            account_id: account.id.to_string(),
            parent_path: String::new(),
            name: "Projects".to_owned(),
            separator: "/".to_owned(),
            special_use: None,
            local_only: false,
        },
    )
    .expect_err("read-only create must fail");

    assert!(error.contains("read-only"), "{error}");
    assert!(
        store
            .list_folders(account.id)
            .expect("folders list")
            .is_empty()
    );
    assert!(
        store
            .list_pending_outbox_operations(10)
            .expect("pending lists")
            .is_empty()
    );
}

#[test]
fn folder_create_local_only_allowed_on_read_only_account() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("readonly@example.com");
    store.insert_account(&account).expect("account inserts");
    let config = read_only_policy_config(&account.email);

    let result = folder_create_with_store(
        &store,
        &config,
        FolderCreateRequestDto {
            account_id: account.id.to_string(),
            parent_path: String::new(),
            name: "Local".to_owned(),
            separator: "/".to_owned(),
            special_use: None,
            local_only: true,
        },
    )
    .expect("local-only create ok");

    assert!(result.queued_sync_operation_id.is_none());
    assert_eq!(
        store.list_folders(account.id).expect("folders list").len(),
        1
    );
    assert!(
        store
            .list_pending_outbox_operations(10)
            .expect("pending lists")
            .is_empty()
    );
}

#[test]
fn folder_rename_blocks_read_only_without_local_change_or_outbox() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("readonly@example.com");
    let folder = custom_folder_for_test(account.id, "Projects");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&folder).expect("folder inserts");
    let config = read_only_policy_config(&account.email);

    let error = folder_rename_with_store(
        &store,
        &config,
        FolderRenameRequestDto {
            folder_id: folder.id.to_string(),
            new_name: "Renamed".to_owned(),
            separator: "/".to_owned(),
        },
    )
    .expect_err("read-only rename must fail");

    assert!(error.contains("read-only"), "{error}");
    let after = store.folder_by_id(folder.id).expect("folder still exists");
    assert_eq!(after.name, "Projects");
    assert_eq!(after.path, "Projects");
    assert!(
        store
            .list_pending_outbox_operations(10)
            .expect("pending lists")
            .is_empty()
    );
}

#[test]
fn folder_delete_blocks_read_only_without_local_delete_or_outbox() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("readonly@example.com");
    let folder = custom_folder_for_test(account.id, "Projects");
    let message = message_for_test(account.id, folder.id, "keep-me");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&folder).expect("folder inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    let config = read_only_policy_config(&account.email);

    let error = folder_delete_with_store(&store, &config, folder.id)
        .expect_err("read-only delete must fail");

    assert!(error.contains("read-only"), "{error}");
    assert!(store.folder_by_id(folder.id).is_ok());
    assert!(store.message_envelope(message.id).is_ok());
    assert!(
        store
            .list_pending_outbox_operations(10)
            .expect("pending lists")
            .is_empty()
    );
}

#[test]
fn folder_delete_enqueues_before_local_remove_for_writable_account() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("writer@example.com");
    let folder = custom_folder_for_test(account.id, "Projects");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&folder).expect("folder inserts");

    let (dto, _orphans) = folder_delete_with_store(&store, &AppConfig::default(), folder.id)
        .expect("writable delete ok");

    assert!(dto.queued_sync_operation_id.is_some());
    assert!(store.folder_by_id(folder.id).is_err());
    let pending = store
        .list_pending_outbox_operations(10)
        .expect("pending lists");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].kind, OutboxOperationKind::DeleteFolder);
}

#[test]
fn folder_move_blocks_read_only_parent_change() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("readonly@example.com");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let folder = custom_folder_for_test(account.id, "Projects");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store.insert_folder(&folder).expect("folder inserts");
    let config = read_only_policy_config(&account.email);

    let error = folder_move_with_store(
        &store,
        &config,
        FolderMoveRequestDto {
            folder_id: folder.id.to_string(),
            new_parent_id: Some(inbox.id.to_string()),
            before_folder_id: None,
            separator: "/".to_owned(),
        },
    )
    .expect_err("read-only move must fail");

    assert!(error.contains("read-only"), "{error}");
    let after = store.folder_by_id(folder.id).expect("folder still exists");
    assert_eq!(after.parent_id, None);
    assert_eq!(after.path, "Projects");
    assert!(
        store
            .list_pending_outbox_operations(10)
            .expect("pending lists")
            .is_empty()
    );
}

#[test]
fn folder_delete_with_store_rejects_system_special_use() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("writer@example.com");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");

    let error = folder_delete_with_store(&store, &AppConfig::default(), inbox.id)
        .expect_err("system folder delete must fail");

    assert!(error.contains("系统文件夹不可删除"), "{error}");
    assert!(store.folder_by_id(inbox.id).is_ok());
    assert!(
        store
            .list_pending_outbox_operations(10)
            .expect("pending lists")
            .is_empty()
    );
}
