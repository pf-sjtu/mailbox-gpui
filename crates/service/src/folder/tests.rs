use super::*;
use crate::tests::{account_for_test, custom_folder_for_test, message_for_test};

#[test]
fn system_special_use_folders_cannot_be_deleted() {
    let (store, account) = folder_account(ProtocolKind::ImapSmtp);
    for special_use in [
        SpecialUse::Inbox,
        SpecialUse::Sent,
        SpecialUse::Drafts,
        SpecialUse::Trash,
        SpecialUse::Junk,
        SpecialUse::Archive,
    ] {
        let folder = crate::tests::folder_for_test(account.id, special_use.as_str(), special_use);
        store.insert_folder(&folder).unwrap();
        assert!(is_system_folder(&store, &folder).unwrap());
        assert!(folder_delete_with_store(&store, &AppConfig::default(), folder.id).is_err());
    }
    let ordinary = custom_folder_for_test(account.id, "Projects");
    store.insert_folder(&ordinary).unwrap();
    assert!(!is_system_folder(&store, &ordinary).unwrap());
}

#[test]
fn system_inbox_rename_is_rejected_before_local_or_remote_change() {
    let (store, account) = folder_account(ProtocolKind::ImapSmtp);
    let inbox = crate::tests::folder_for_test(account.id, "INBOX", SpecialUse::Inbox);
    store.insert_folder(&inbox).unwrap();
    let result = folder_rename_with_store(
        &store,
        &AppConfig::default(),
        FolderRenameRequestDto {
            folder_id: inbox.id.to_string(),
            new_name: "错误改名".to_owned(),
            separator: "/".to_owned(),
        },
    );
    assert!(result.is_err());
    assert_eq!(store.folder_by_id(inbox.id).unwrap().path, "INBOX");
    assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());
}

#[test]
fn legacy_local_folder_is_excluded_from_sync_and_never_claimed_by_discovery() {
    for protocol in [ProtocolKind::ImapSmtp, ProtocolKind::Exchange] {
        let (store, account) = folder_account(protocol);
        let config = AppConfig::default();
        let mut parent = custom_folder_for_test(account.id, "本地上级");
        parent.path = "Archive".to_owned();
        store.insert_local_folder(&parent).unwrap();
        let mut legacy = custom_folder_for_test(account.id, "本地归档");
        legacy.path = "Archive/Legacy".to_owned();
        legacy.parent_id = Some(parent.id);
        store.insert_local_folder(&legacy).unwrap();
        let message = message_for_test(account.id, legacy.id, "只在本地的邮件");
        store.insert_message_envelope(&message).unwrap();

        assert!(store.list_remote_folders(account.id).unwrap().is_empty());
        assert!(
            crate::sync_commands::validate_remote_folder_scope(&store, &account, &[legacy.id])
                .is_err()
        );
        let mut child = custom_folder_for_test(account.id, "远端旧子目录");
        child.path = "Archive/Legacy/Remote".to_owned();
        child.parent_id = Some(legacy.id);
        store.insert_folder(&child).unwrap();

        folder_rename_with_store(
            &store,
            &config,
            FolderRenameRequestDto {
                folder_id: legacy.id.to_string(),
                new_name: "本地新名字".to_owned(),
                separator: "/".to_owned(),
            },
        )
        .unwrap();
        assert_eq!(store.folder_by_id(child.id).unwrap().path, child.path);

        let mut discovered = custom_folder_for_test(account.id, "远端归档");
        discovered.path = legacy.path.clone();
        let remote = store.upsert_remote_folder(&discovered).unwrap();
        assert_ne!(remote.id, legacy.id);
        assert_eq!(remote.path, legacy.path);
        if protocol == ProtocolKind::ImapSmtp {
            store
                .persist_imap_folder_discovery(
                    account.id,
                    &[(remote.clone(), Some('/')), (child.clone(), Some('/'))],
                )
                .unwrap();
        } else {
            store.set_folder_parent(child.id, Some(remote.id)).unwrap();
        }
        let stored = store.folder_by_id(legacy.id).unwrap();
        assert_eq!(stored.parent_id, Some(parent.id));
        assert_eq!(stored.name, "本地新名字");
        assert!(stored.path.starts_with("local:"));
        assert_eq!(
            store.message_envelope(message.id).unwrap().folder_id,
            legacy.id
        );
        assert_eq!(
            store.folder_by_id(child.id).unwrap().parent_id,
            Some(remote.id)
        );
        assert!(
            crate::sync_commands::validate_remote_folder_scope(&store, &account, &[remote.id])
                .is_ok()
        );
        assert!(
            crate::sync_commands::validate_remote_folder_scope(
                &store,
                &account,
                &[remote.id, legacy.id]
            )
            .is_err()
        );
    }
}

fn folder_account(protocol: ProtocolKind) -> (MailboxStore, Account) {
    let store = MailboxStore::open(":memory:").expect("打开隔离库");
    let mut account = account_for_test("folder-test@example.test");
    account.protocol = protocol;
    store.insert_account(&account).expect("添加账户");
    (store, account)
}

fn create_request(account: &Account, local_only: bool) -> FolderCreateRequestDto {
    FolderCreateRequestDto {
        account_id: account.id.to_string(),
        parent_path: String::new(),
        name: "新目录".to_owned(),
        separator: "/".to_owned(),
        special_use: None,
        local_only,
    }
}

fn move_request(source: Uuid, parent: Option<Uuid>, before: Option<Uuid>) -> FolderMoveRequestDto {
    FolderMoveRequestDto {
        folder_id: source.to_string(),
        new_parent_id: parent.map(|id| id.to_string()),
        before_folder_id: before.map(|id| id.to_string()),
        separator: "/".to_owned(),
    }
}

#[test]
fn unsupported_remote_operations_preserve_folders_messages_and_queue() {
    for protocol in [
        ProtocolKind::Jmap,
        ProtocolKind::Pop3Smtp,
        ProtocolKind::TempEmail,
        ProtocolKind::Exchange,
    ] {
        let (store, account) = folder_account(protocol);
        let config = AppConfig::default();
        let folder = custom_folder_for_test(account.id, "已存在");
        store.insert_folder(&folder).unwrap();
        let message = message_for_test(account.id, folder.id, "保留邮件");
        store.insert_message_envelope(&message).unwrap();

        assert!(
            folder_create_with_store(&store, &config, create_request(&account, false)).is_err(),
            "{protocol:?}"
        );
        let rename = FolderRenameRequestDto {
            folder_id: folder.id.to_string(),
            new_name: "错误改名".to_owned(),
            separator: "/".to_owned(),
        };
        assert!(
            folder_rename_with_store(&store, &config, rename).is_err(),
            "{protocol:?}"
        );
        assert!(
            folder_delete_with_store(&store, &config, folder.id).is_err(),
            "{protocol:?}"
        );
        folder_set_subscription_with_store(&store, &config, folder.id, false).unwrap();

        assert_eq!(store.list_folders(account.id).unwrap().len(), 1);
        let stored = store.folder_by_id(folder.id).unwrap();
        assert_eq!(stored.name, folder.name);
        assert_eq!(stored.path, folder.path);
        assert!(!stored.subscribed);
        assert_eq!(
            store.message_envelope(message.id).unwrap().folder_id,
            folder.id
        );
        assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());
    }
}

#[test]
fn sibling_order_preserves_remote_path_and_rejects_unsupported_reparent() {
    let (store, account) = folder_account(ProtocolKind::Jmap);
    let config = AppConfig::default();
    let mut folder = custom_folder_for_test(account.id, "显示名");
    folder.path = "jmap:remote-id".to_owned();
    let sibling = custom_folder_for_test(account.id, "同级");
    store.insert_folder(&folder).unwrap();
    store.insert_folder(&sibling).unwrap();

    let reordered = folder_move_with_store(
        &store,
        &config,
        move_request(folder.id, None, Some(sibling.id)),
    )
    .unwrap();
    assert!(reordered.queued_sync_operation_id.is_none());
    assert_eq!(store.folder_by_id(folder.id).unwrap().path, folder.path);
    assert_eq!(
        store.list_folder_sort_orders(account.id).unwrap()[&folder.id],
        0
    );

    let result = folder_move_with_store(
        &store,
        &config,
        move_request(folder.id, Some(sibling.id), None),
    );
    assert!(result.is_err());
    let stored = store.folder_by_id(folder.id).unwrap();
    assert!(stored.parent_id.is_none());
    assert_eq!(stored.path, folder.path);
    assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());
}

#[test]
fn local_folders_remain_manageable_and_keep_local_marker() {
    let (store, account) = folder_account(ProtocolKind::Jmap);
    let config = AppConfig::default();
    let parent = custom_folder_for_test(account.id, "父目录");
    store.insert_folder(&parent).unwrap();
    let created =
        folder_create_with_store(&store, &config, create_request(&account, true)).unwrap();
    assert!(created.queued_sync_operation_id.is_none());
    let id = Uuid::parse_str(&created.folder_id).unwrap();
    let metadata = store.list_folder_local_metadata(account.id).unwrap();
    let listed =
        FolderDto::from_folder_with_local_meta(store.folder_by_id(id).unwrap(), metadata.get(&id));
    assert!(listed.local_only);
    assert!(!FolderDto::from_folder(parent.clone()).local_only);

    let renamed = folder_rename_with_store(
        &store,
        &config,
        FolderRenameRequestDto {
            folder_id: created.folder_id,
            new_name: "改名".to_owned(),
            separator: "/".to_owned(),
        },
    )
    .unwrap();
    assert!(renamed.queued_sync_operation_id.is_none());
    let moved =
        folder_move_with_store(&store, &config, move_request(id, Some(parent.id), None)).unwrap();
    assert!(moved.queued_sync_operation_id.is_none());
    assert_eq!(store.folder_by_id(id).unwrap().parent_id, Some(parent.id));
    let (deleted, _) = folder_delete_with_store(&store, &config, id).unwrap();
    assert!(deleted.queued_sync_operation_id.is_none());
    assert!(store.folder_by_id(id).is_err());
    assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());
}

#[test]
fn supported_remote_reparent_keeps_protocol_specific_path_and_payload() {
    for (protocol, kind, source_path, parent_path, expected_path) in [
        (
            ProtocolKind::ImapSmtp,
            OutboxOperationKind::RenameFolder,
            "&W1BRbl9V-",
            "Target",
            "Target/&W1BRbl9V-",
        ),
        (
            ProtocolKind::Exchange,
            OutboxOperationKind::MoveFolder,
            "ews:source-id",
            "ews:target-id",
            "ews:source-id",
        ),
    ] {
        let (store, account) = folder_account(protocol);
        let config = AppConfig::default();
        let mut source = custom_folder_for_test(account.id, "子目录");
        source.path = source_path.to_owned();
        let mut parent = custom_folder_for_test(account.id, "目标");
        parent.path = parent_path.to_owned();
        store.insert_folder(&source).unwrap();
        store.insert_folder(&parent).unwrap();
        if protocol == ProtocolKind::ImapSmtp {
            store
                .persist_imap_folder_discovery(
                    account.id,
                    &[(source.clone(), Some('/')), (parent.clone(), Some('/'))],
                )
                .unwrap();
        }
        let local =
            folder_create_with_store(&store, &config, create_request(&account, true)).unwrap();
        let local_id = Uuid::parse_str(&local.folder_id).unwrap();
        assert!(
            folder_move_with_store(
                &store,
                &config,
                move_request(source.id, Some(local_id), None)
            )
            .is_err()
        );
        assert!(store.folder_by_id(source.id).unwrap().parent_id.is_none());
        assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());

        let moved = folder_move_with_store(
            &store,
            &config,
            move_request(source.id, Some(parent.id), None),
        )
        .unwrap();
        let stored = store.folder_by_id(source.id).unwrap();
        assert_eq!(stored.parent_id, Some(parent.id));
        assert_eq!(stored.path, expected_path);
        let operations = store.list_pending_outbox_operations(10).unwrap();
        assert_eq!(operations.len(), 1);
        assert_eq!(
            moved.queued_sync_operation_id,
            Some(operations[0].id.to_string())
        );
        assert_eq!(operations[0].kind, kind);
        let payload: serde_json::Value = serde_json::from_str(&operations[0].payload_json).unwrap();
        if protocol == ProtocolKind::Exchange {
            assert_eq!(payload["remote_folder_id"], "source-id");
            assert_eq!(payload["to_parent_remote_id"], "target-id");
        } else {
            assert_eq!(payload["from"], source_path);
            assert_eq!(payload["to"], expected_path);
        }
    }
}

#[test]
fn imap_reparent_uses_list_delimiter_and_keeps_wire_names_verbatim() {
    let (store, account) = folder_account(ProtocolKind::ImapSmtp);
    for (delimiter, name, source_path, parent_path, expected) in [
        (
            '/',
            "项目&",
            "&mHl27g-&-",
            "Reports.",
            "Reports./&mHl27g-&-",
        ),
        ('.', "Child/!", "Child/!", "Projects", "Projects.Child/!"),
    ] {
        let mut source = custom_folder_for_test(account.id, name);
        source.path = source_path.to_owned();
        let mut parent = custom_folder_for_test(account.id, parent_path);
        parent.path = parent_path.to_owned();
        store.insert_folder(&source).unwrap();
        store.insert_folder(&parent).unwrap();
        store
            .persist_imap_folder_discovery(
                account.id,
                &[
                    (source.clone(), Some(delimiter)),
                    (parent.clone(), Some(delimiter)),
                ],
            )
            .unwrap();
        // 旧客户端请求中的分隔符与该 LIST 证据可能不一致。
        let change = folder_move_with_store(
            &store,
            &AppConfig::default(),
            move_request(source.id, Some(parent.id), None),
        )
        .unwrap();
        let id: Uuid = change.queued_sync_operation_id.unwrap().parse().unwrap();
        let operation = store
            .list_pending_outbox_operations(10)
            .unwrap()
            .into_iter()
            .find(|row| row.id == id)
            .unwrap();
        let payload: serde_json::Value = serde_json::from_str(&operation.payload_json).unwrap();
        assert_eq!(
            store.folder_by_id(source.id).unwrap().path,
            expected,
            "LIST delimiter {delimiter}"
        );
        assert_eq!(payload["from"], source_path);
        assert_eq!(payload["to"], expected);
    }
}

#[test]
fn imap_reparent_preserves_list_namespaces_and_rewrites_only_descendants() {
    for (separator, literal) in [('/', '.'), ('.', '/'), ('^', '.')] {
        let (store, account) = folder_account(ProtocolKind::ImapSmtp);
        let source = custom_folder_for_test(account.id, "Source");
        let reports = custom_folder_for_test(account.id, "Reports");
        let mut peer = custom_folder_for_test(account.id, "Peer");
        peer.path = format!("Reports{literal}2024");
        let mut other_namespace = custom_folder_for_test(account.id, "Another namespace");
        other_namespace.path = format!("Source{separator}Literal");
        let mut child = custom_folder_for_test(account.id, "Child");
        child.path = format!("Source{separator}Child");
        child.parent_id = Some(source.id);
        let mut grandchild = custom_folder_for_test(account.id, "Grandchild");
        grandchild.path = format!("{}{separator}Grandchild", child.path);
        grandchild.parent_id = Some(child.id);
        store
            .persist_imap_folder_discovery(
                account.id,
                &[
                    (reports.clone(), Some(separator)),
                    (source.clone(), Some(separator)),
                    (peer.clone(), Some(separator)),
                    (child.clone(), Some(separator)),
                    (grandchild.clone(), Some(separator)),
                    (other_namespace.clone(), Some(literal)),
                ],
            )
            .unwrap();
        assert_eq!(store.folder_by_id(peer.id).unwrap().parent_id, None);
        assert_eq!(
            store.folder_by_id(child.id).unwrap().parent_id,
            Some(source.id)
        );
        let result = folder_move_with_store(
            &store,
            &AppConfig::default(),
            move_request(source.id, Some(reports.id), None),
        )
        .unwrap();
        assert_eq!(store.folder_by_id(peer.id).unwrap().parent_id, None);
        let unaffected = store.folder_by_id(other_namespace.id).unwrap();
        assert_eq!(unaffected.path, other_namespace.path);
        assert_eq!(unaffected.parent_id, None);
        let moved = store.folder_by_id(source.id).unwrap();
        assert_eq!(moved.parent_id, Some(reports.id));
        assert_eq!(moved.path, format!("Reports{separator}Source"));
        let stored_child = store.folder_by_id(child.id).unwrap();
        assert_eq!(stored_child.parent_id, Some(source.id));
        assert_eq!(stored_child.path, format!("{}{separator}Child", moved.path));
        let stored_grandchild = store.folder_by_id(grandchild.id).unwrap();
        assert_eq!(stored_grandchild.parent_id, Some(child.id));
        assert_eq!(
            stored_grandchild.path,
            format!("{}{separator}Grandchild", stored_child.path)
        );
        let operation = result.queued_sync_operation_id.unwrap().parse().unwrap();
        assert!(store.claim_outbox_operation(operation).unwrap());
        store
            .mark_outbox_operation_failed(operation, r#"{"code":"confirmed-rejection"}"#)
            .unwrap();
        let restored = store.folder_by_id(source.id).unwrap();
        assert_eq!(restored.path, source.path);
        assert!(restored.parent_id.is_none());
        assert_eq!(
            store.folder_by_id(grandchild.id).unwrap().path,
            grandchild.path
        );
        assert_eq!(
            store.folder_by_id(other_namespace.id).unwrap().path,
            other_namespace.path
        );
    }
}

#[test]
fn confirmed_remote_folder_move_failure_restores_parent_and_imap_descendant_paths() {
    for protocol in [ProtocolKind::ImapSmtp, ProtocolKind::Exchange] {
        let (store, account) = folder_account(protocol);
        let config = AppConfig::default();
        let mut source = custom_folder_for_test(account.id, "Source");
        let mut parent = custom_folder_for_test(account.id, "Destination");
        let mut child = custom_folder_for_test(account.id, "Child");
        child.parent_id = Some(source.id);
        if protocol == ProtocolKind::Exchange {
            source.path = "ews:source".into();
            parent.path = "ews:destination".into();
            child.path = "ews:child".into();
        } else {
            child.path = "Source/Child".into();
        }
        for folder in [&source, &parent, &child] {
            store.insert_folder(folder).unwrap();
        }
        if protocol == ProtocolKind::ImapSmtp {
            store
                .persist_imap_folder_discovery(
                    account.id,
                    &[
                        (source.clone(), Some('/')),
                        (parent.clone(), Some('/')),
                        (child.clone(), Some('/')),
                    ],
                )
                .unwrap();
        }
        let result = folder_move_with_store(
            &store,
            &config,
            move_request(source.id, Some(parent.id), None),
        )
        .unwrap();
        let operation =
            Uuid::parse_str(result.queued_sync_operation_id.as_deref().unwrap()).unwrap();
        assert_eq!(
            store.folder_by_id(source.id).unwrap().parent_id,
            Some(parent.id)
        );
        assert!(store.claim_outbox_operation(operation).unwrap());
        store
            .mark_outbox_operation_failed(operation, r#"{"code":"confirmed-rejection"}"#)
            .unwrap();
        assert_eq!(store.folder_by_id(source.id).unwrap().parent_id, None);
        assert_eq!(store.folder_by_id(source.id).unwrap().path, source.path);
        assert_eq!(store.folder_by_id(child.id).unwrap().path, child.path);
        assert!(
            !store
                .list_folder_sort_orders(account.id)
                .unwrap()
                .contains_key(&source.id)
        );
    }
}
