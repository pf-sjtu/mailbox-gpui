use super::*;
use mailbox_core::{OutboxOperation, OutboxOperationKind, OutboxOperationStatus};

#[test]
fn failed_sibling_order_rolls_back_folder_move_and_outbox() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("move.sqlite");
    let store = MailboxStore::open(&path).unwrap();
    let reader = MailboxStore::open(&path).unwrap();
    let account = seed_account(&store);
    let source = folder(account.id, "Source", "Source", None, true);
    let parent = folder(account.id, "Parent", "Parent", None, true);
    let child = folder(account.id, "Child", "Source/Child", None, true);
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
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER fail_sibling_order BEFORE INSERT ON folder_local_meta
             BEGIN SELECT RAISE(ABORT, 'injected sibling order failure'); END;",
        )
        .unwrap();
    let operation = OutboxOperation {
        id: Uuid::new_v4(),
        account_id: account.id,
        kind: OutboxOperationKind::RenameFolder,
        payload_json: serde_json::json!({
            "folder_id": source.id, "from": "Source", "to": "Parent/Source",
        })
        .to_string(),
        status: OutboxOperationStatus::Pending,
        retry_count: 0,
        last_error_json: None,
    };
    let error = store
        .folder_transaction(std::convert::identity, || {
            store.reparent_folder_imap(source.id, Some(parent.id), "Parent/Source", '/')?;
            store.enqueue_outbox_operation(&operation)?;
            store.reorder_folder_siblings(&[source.id])
        })
        .unwrap_err();
    assert!(format!("{error:?}").contains("injected sibling order failure"));
    assert_eq!(reader.folder_by_id(source.id).unwrap().path, source.path);
    assert_eq!(reader.folder_by_id(source.id).unwrap().parent_id, None);
    let stored_child = reader.folder_by_id(child.id).unwrap();
    assert_eq!(stored_child.path, child.path);
    assert_eq!(stored_child.parent_id, Some(source.id));
    assert!(
        reader
            .list_pending_outbox_operations(10)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn failed_imap_list_parent_restore_rolls_back_rows_and_evidence() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("list.sqlite");
    let store = MailboxStore::open(&path).unwrap();
    let reader = MailboxStore::open(&path).unwrap();
    let account = seed_account(&store);
    let parent = folder(account.id, "Work", "Work", None, true);
    let child = folder(
        account.id,
        "2026",
        "Work/2026",
        Some(SpecialUse::Junk),
        true,
    );
    store
        .persist_imap_folder_discovery(
            account.id,
            &[(parent.clone(), Some('/')), (child.clone(), Some('/'))],
        )
        .unwrap();
    assert_eq!(
        reader.folder_by_id(child.id).unwrap().parent_id,
        Some(parent.id)
    );

    let mut parent_update = folder(account.id, "Updated", "Work", None, true);
    parent_update.subscribed = false;
    let child_update = folder(account.id, "Updated child", "Work/2026", None, true);
    let added = folder(account.id, "New", "Work/New", None, true);
    let local = folder(account.id, "Local only", "Work/New", None, true);
    store.insert_local_folder(&local).unwrap();
    let connection = rusqlite::Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER fail_list_restore BEFORE UPDATE OF parent_id ON folders
             WHEN NEW.parent_id IS NOT NULL AND NEW.path = 'Work/2026'
             BEGIN SELECT RAISE(ABORT, 'injected LIST parent restore failure'); END;",
        )
        .unwrap();
    let error = store
        .persist_imap_folder_discovery(
            account.id,
            &[
                (parent_update, Some('/')),
                (added.clone(), Some('/')),
                (child_update, Some('/')),
            ],
        )
        .unwrap_err();
    assert!(format!("{error:?}").contains("injected LIST parent restore failure"));
    let stored = reader.folder_by_id(child.id).unwrap();
    assert_eq!(stored.parent_id, Some(parent.id));
    assert_eq!(stored.name, child.name);
    assert_eq!(reader.folder_by_id(parent.id).unwrap().name, parent.name);
    assert_eq!(reader.list_folders(account.id).unwrap().len(), 3);
    assert!(reader.folder_by_id(added.id).is_err());
    assert_eq!(reader.folder_by_id(local.id).unwrap().path, local.path);
    assert_eq!(
        reader.imap_folder_role(&stored).unwrap(),
        Some(Some(SpecialUse::Junk))
    );
    assert_eq!(
        reader.imap_folder_hierarchy(&stored).unwrap(),
        Some(Some('/'))
    );
}
