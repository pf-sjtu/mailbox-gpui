//! 文件夹本地映射与订阅测试。

#[path = "support/legacy_search.rs"]
mod legacy_search;

use mailbox_core::{
    Account, AccountStatus, AuthType, Folder, FolderLocalMeta, MessageEnvelope, ProtocolKind,
    SavedSearch, SpecialUse,
};
use mailbox_storage::MailboxStore;
use uuid::Uuid;

#[test]
fn upsert_folder_preserves_existing_id_and_updates_metadata() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let original = folder(account.id, "Inbox", "INBOX", Some(SpecialUse::Inbox), true);
    store
        .insert_folder(&original)
        .expect("original folder inserts");

    let replacement = folder(
        account.id,
        "收件箱",
        "INBOX",
        Some(SpecialUse::Inbox),
        false,
    );
    let stored = store
        .upsert_folder(&replacement)
        .expect("folder upserts on path");

    assert_eq!(stored.id, original.id);
    assert_eq!(stored.name, "收件箱");
    assert!(!stored.subscribed);
    assert_eq!(stored.special_use, Some(SpecialUse::Inbox));
}

#[test]
fn lists_folders_in_special_use_then_path_order() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    for folder in [
        folder(account.id, "Zeta", "Zeta", None, true),
        folder(
            account.id,
            "Drafts",
            "Drafts",
            Some(SpecialUse::Drafts),
            true,
        ),
        folder(account.id, "Sent", "Sent", Some(SpecialUse::Sent), true),
        folder(account.id, "Inbox", "INBOX", Some(SpecialUse::Inbox), true),
        folder(account.id, "Alpha", "Alpha", None, true),
    ] {
        store.insert_folder(&folder).expect("folder inserts");
    }

    let folders = store.list_folders(account.id).expect("folders list");
    let names = folders
        .into_iter()
        .map(|folder| folder.name)
        .collect::<Vec<_>>();

    assert_eq!(names, vec!["Inbox", "Sent", "Drafts", "Alpha", "Zeta"]);
}

#[test]
fn subscription_and_manual_special_use_updates_preserve_cached_folder() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let folder = folder(account.id, "Spam", "Spam", None, true);
    store.insert_folder(&folder).expect("folder inserts");

    store
        .update_folder_subscription(folder.id, false)
        .expect("subscription updates");
    store
        .set_folder_special_use(folder.id, Some(SpecialUse::Junk))
        .expect("special use updates");

    let stored = store
        .list_folders(account.id)
        .expect("folders list")
        .into_iter()
        .find(|stored| stored.id == folder.id)
        .expect("folder remains cached");
    assert!(!stored.subscribed);
    assert_eq!(stored.special_use, Some(SpecialUse::Junk));
}

fn seed_account(store: &MailboxStore) -> Account {
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    store.insert_account(&account).expect("account inserts");
    account
}

fn folder(
    account_id: Uuid,
    name: &str,
    path: &str,
    special_use: Option<SpecialUse>,
    subscribed: bool,
) -> Folder {
    Folder {
        id: Uuid::new_v4(),
        account_id,
        name: name.to_owned(),
        path: path.to_owned(),
        special_use,
        subscribed,
        parent_id: None,
    }
}

#[test]
fn insert_folder_persists_parent_id() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let parent = folder(account.id, "Work", "Work", None, true);
    let mut child = folder(account.id, "2026", "Work/2026", None, true);
    child.parent_id = Some(parent.id);
    store.insert_folder(&parent).expect("parent inserts");
    store.insert_folder(&child).expect("child inserts");

    let loaded = store.list_folders(account.id).expect("list");
    let child_row = loaded.iter().find(|f| f.id == child.id).expect("child");
    assert_eq!(child_row.parent_id, Some(parent.id));
}

#[test]
fn reparents_folder_imap_and_cascades_child_paths() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let work = folder(account.id, "Work", "Work", None, true);
    let archive = folder(account.id, "Archive", "Archive", None, true);
    let mut child = folder(account.id, "2026", "Work/2026", None, true);
    child.parent_id = Some(work.id);
    let mut grandchild = folder(account.id, "Q1", "Work/2026/Q1", None, true);
    grandchild.parent_id = Some(child.id);
    store
        .persist_imap_folder_discovery(
            account.id,
            &[&work, &archive, &child, &grandchild].map(|item| (item.clone(), Some('/'))),
        )
        .expect("LIST persists");

    let affected = store
        .reparent_folder_imap(child.id, Some(archive.id), "Archive/2026", '/')
        .expect("reparent");
    assert!(affected >= 2, "self + descendant");

    let folders = store.list_folders(account.id).expect("list");
    let child_row = folders.iter().find(|f| f.id == child.id).unwrap();
    assert_eq!(child_row.path, "Archive/2026");
    assert_eq!(child_row.parent_id, Some(archive.id));
    let gc = folders.iter().find(|f| f.id == grandchild.id).unwrap();
    assert_eq!(gc.path, "Archive/2026/Q1");
}

#[test]
fn rejects_reparent_into_descendant() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let parent = folder(account.id, "Work", "Work", None, true);
    let mut child = folder(account.id, "2026", "Work/2026", None, true);
    child.parent_id = Some(parent.id);
    store.insert_folder(&parent).expect("insert");
    store.insert_folder(&child).expect("insert");

    let err = store
        .reparent_folder_imap(parent.id, Some(child.id), "Work/2026/Work", '/')
        .expect_err("cycle");
    assert!(
        format!("{err:?}").contains("FOLDER_MOVE_CYCLE") || format!("{err}").contains("cycle"),
        "{err}"
    );
}

#[test]
fn reorders_folder_siblings_sort_order() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let a = folder(account.id, "A", "A", None, true);
    let b = folder(account.id, "B", "B", None, true);
    let c = folder(account.id, "C", "C", None, true);
    for item in [&a, &b, &c] {
        store.insert_folder(item).expect("insert");
    }
    store
        .reorder_folder_siblings(&[c.id, a.id, b.id])
        .expect("reorder");
    let orders = store.list_folder_sort_orders(account.id).expect("orders");
    assert_eq!(orders.get(&c.id), Some(&0));
    assert_eq!(orders.get(&a.id), Some(&1));
    assert_eq!(orders.get(&b.id), Some(&2));
}

#[test]
fn reparent_folder_ews_only_updates_parent() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let parent = folder(account.id, "P", "ews:PARENT", None, true);
    let mut child = folder(account.id, "C", "ews:CHILD", None, true);
    child.parent_id = None;
    store.insert_folder(&parent).expect("insert");
    store.insert_folder(&child).expect("insert");
    store
        .reparent_folder_ews(child.id, Some(parent.id))
        .expect("reparent ews");
    let loaded = store.folder_by_id(child.id).expect("load");
    assert_eq!(loaded.parent_id, Some(parent.id));
    assert_eq!(loaded.path, "ews:CHILD", "EWS path must not change");
}

#[test]
fn renames_folder_and_cascades_child_paths() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let parent = folder(account.id, "Work", "Work", None, true);
    let child = folder(account.id, "2026", "Work/2026", None, true);
    let grandchild = folder(account.id, "Q1", "Work/2026/Q1", None, true);
    let sibling = folder(account.id, "Workshop", "Workshop", None, true);
    store
        .persist_imap_folder_discovery(
            account.id,
            &[&parent, &child, &grandchild, &sibling].map(|item| (item.clone(), Some('/'))),
        )
        .expect("LIST persists");

    let affected = store
        .rename_folder_local(parent.id, "Office", "Office", Some('/'))
        .expect("rename succeeds");
    assert_eq!(affected, 3, "self + 2 descendants");

    let folders = store.list_folders(account.id).expect("list");
    let path_of = |id: Uuid| folders.iter().find(|f| f.id == id).unwrap().path.clone();
    assert_eq!(path_of(parent.id), "Office");
    assert_eq!(path_of(child.id), "Office/2026");
    assert_eq!(path_of(grandchild.id), "Office/2026/Q1");
    // 前缀相近的兄弟（Workshop）不应被 Work 前缀误伤。
    assert_eq!(path_of(sibling.id), "Workshop");
}

#[test]
fn deletes_folder_cascades_messages() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let target = folder(account.id, "Temp", "Temp", None, true);
    store.insert_folder(&target).expect("folder inserts");
    let message = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account.id,
        folder_id: target.id,
        from: mailbox_core::EmailAddress {
            display_name: None,
            address: "a@example.com".to_owned(),
        },
        subject: "hi".to_owned(),
        snippet: "hi".to_owned(),
        seen: false,
        flagged: false,
        pinned: false,
        has_attachment: false,
        date_epoch: None,
        thread_id: None,
        rfc_message_id: None,
        in_reply_to: None,
        snoozed_until_epoch: None,
        category_bucket: None,
        sub_kind: None,
        extracted_code: None,
        is_vip: false,
    };
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    assert_eq!(store.message_count().expect("count"), 1);

    let deleted = store.delete_folder_local(target.id).expect("delete");
    assert_eq!(deleted, 1);
    assert_eq!(store.message_count().expect("count"), 0);
    assert!(store.delete_folder_local(target.id).is_err());
}

#[test]
fn stores_folder_local_meta_and_sync_scope() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let subscribed = folder(account.id, "A", "A", None, true);
    let unsubscribed = folder(account.id, "B", "B", None, false);
    store.insert_folder(&subscribed).expect("inserts");
    store.insert_folder(&unsubscribed).expect("inserts");

    let meta = FolderLocalMeta {
        folder_id: subscribed.id,
        color: Some("#3b82f6".to_owned()),
        local_only: true,
        sort_order: Some(5),
    };
    store.upsert_folder_local_meta(&meta).expect("meta upsert");
    assert_eq!(
        store.folder_local_meta(subscribed.id).expect("meta read"),
        Some(meta)
    );
    assert_eq!(
        store.folder_local_meta(unsubscribed.id).expect("none"),
        None
    );

    let scoped = store
        .folders_in_sync_scope(account.id, true)
        .expect("scope");
    assert_eq!(scoped.len(), 1);
    assert_eq!(scoped[0].id, subscribed.id);
    assert_eq!(
        store
            .folders_in_sync_scope(account.id, false)
            .expect("scope")
            .len(),
        2
    );
}

#[test]
fn crud_saved_searches() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = seed_account(&store);
    let mut search = SavedSearch {
        id: Uuid::new_v4(),
        name: "未读发票".to_owned(),
        account_id: Some(account.id),
        query: "is:unread 发票".to_owned(),
        color: Some("#ef4444".to_owned()),
        sort_order: 1,
    };
    store.upsert_saved_search(&search).expect("insert");
    let cross = SavedSearch {
        id: Uuid::new_v4(),
        name: "全部标星".to_owned(),
        account_id: None,
        query: "is:flagged".to_owned(),
        color: None,
        sort_order: 0,
    };
    store.upsert_saved_search(&cross).expect("insert");

    let all = store.list_saved_searches().expect("list");
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].id, cross.id, "sort_order 0 排在前");

    search.name = "已读发票".to_owned();
    store.upsert_saved_search(&search).expect("update");
    let reloaded = store.list_saved_searches().expect("list");
    let updated = reloaded.iter().find(|s| s.id == search.id).unwrap();
    assert_eq!(updated.name, "已读发票");

    assert!(store.delete_saved_search(search.id).expect("delete"));
    assert!(!store.delete_saved_search(search.id).expect("idempotent"));
    assert_eq!(store.list_saved_searches().expect("list").len(), 1);
}

#[test]
fn saved_search_scope_survives_account_removal_and_reopen() {
    for restore_v48 in [false, true] {
        let dir = tempfile::tempdir().expect("fixture directory");
        let path = dir.path().join("mailbox.sqlite");
        let store = MailboxStore::open(&path).expect("open database");
        let account = seed_account(&store);
        let other = Account {
            id: Uuid::new_v4(),
            email: "other@example.com".to_owned(),
            ..account.clone()
        };
        store.insert_account(&other).expect("other account");

        let scoped = SavedSearch {
            id: Uuid::from_u128(1),
            name: "发票".to_owned(),
            account_id: Some(account.id),
            query: "is:unread 发票".to_owned(),
            color: Some("#ef4444".to_owned()),
            sort_order: 3,
        };
        let unrelated = SavedSearch {
            id: Uuid::from_u128(3),
            account_id: Some(other.id),
            ..scoped.clone()
        };
        let all_accounts = SavedSearch {
            id: Uuid::from_u128(2),
            account_id: None,
            ..scoped.clone()
        };
        for item in [&unrelated, &all_accounts, &scoped] {
            store.upsert_saved_search(item).expect("seed saved search");
        }
        drop(store);

        if restore_v48 {
            legacy_search::rewrite(&path, 48);
            let conn = rusqlite::Connection::open(&path).expect("fixture connection");
            conn.execute_batch(
                "DROP TRIGGER IF EXISTS saved_searches_preserve_scope_on_account_delete;
                 DELETE FROM schema_migrations WHERE version > 48;",
            )
            .expect("restore schema 48 marker");
            let has_unavailable_scope: bool = conn
                .query_row(
                    "SELECT EXISTS (SELECT 1 FROM pragma_table_info('saved_searches')
                                    WHERE name = 'unavailable_account_id')",
                    [],
                    |row| row.get(0),
                )
                .expect("inspect scope column");
            if has_unavailable_scope {
                conn.execute_batch(
                    "ALTER TABLE saved_searches DROP COLUMN unavailable_account_id;",
                )
                .expect("restore schema 48 table layout");
            }
        }

        let store = MailboxStore::open(&path).expect("reopen or migrate");
        assert_eq!(
            store.schema_version().unwrap(),
            mailbox_storage::SCHEMA_VERSION
        );
        store.delete_account(account.id).expect("remove account");
        drop(store);
        let store = MailboxStore::open(&path).expect("reopen after removal");
        assert!(
            store
                .account_by_id(account.id)
                .expect("account lookup")
                .is_none()
        );
        assert_eq!(
            store.list_saved_searches().expect("list saved searches"),
            [scoped.clone(), all_accounts.clone(), unrelated.clone()]
        );
        assert!(store.upsert_saved_search(&scoped).is_err());

        let rebound = SavedSearch {
            account_id: Some(other.id),
            ..scoped.clone()
        };
        store.upsert_saved_search(&rebound).expect("reassign scope");
        let made_global = SavedSearch {
            account_id: None,
            ..rebound
        };
        store
            .upsert_saved_search(&made_global)
            .expect("explicit global scope");
        assert_eq!(
            store.list_saved_searches().expect("list edited searches"),
            [made_global, all_accounts, unrelated]
        );
    }
}

#[path = "folders/imap_transactions.rs"]
mod imap_transactions;
