use super::*;
use mailbox_storage::SCHEMA_VERSION;

#[test]
fn v50_migrates_only_proven_exchange_identity_and_keeps_cached_messages_readable() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("mailbox.sqlite");
    drop(MailboxStore::open(&db_path).expect("initial store"));
    super::legacy_search::rewrite(&db_path, 49);
    let conn = rusqlite::Connection::open(&db_path).expect("raw fixture conn");
    conn.execute_batch(
        "DROP INDEX idx_messages_ews_item;
         ALTER TABLE messages DROP COLUMN ews_item_id;
         DELETE FROM schema_migrations WHERE version > 49;",
    )
    .expect("schema v49 shape");
    let account = Uuid::new_v4();
    let folder = Uuid::new_v4();
    conn.execute(
        "INSERT INTO accounts (id,email,display_name,protocol,auth_type,status)
         VALUES (?1,'ews@example.com','Exchange','Exchange','AppPassword','active')",
        [account.to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO folders (id,account_id,name,path) VALUES (?1,?2,'Inbox','inbox')",
        (folder.to_string(), account.to_string()),
    )
    .unwrap();
    let original = MailboxStore::initial_ews_message_id(account, "confirmed");
    let duplicate = Uuid::new_v4();
    let cached = MailboxStore::initial_ews_message_id(account, "cached-item");
    let moved = MailboxStore::initial_ews_message_id(account, "before-move");
    let copied = Uuid::new_v4();
    let pending = Uuid::new_v4();
    for (message, reference) in [
        (original, "ews-item:confirmed"),
        (duplicate, "ews-item:confirmed"),
        (cached, "messages/cached.eml"),
        (moved, "ews-item:after-move"),
        (copied, "ews-item:after-copy"),
        (pending, "ews-item:pending-copy"),
    ] {
        conn.execute(
            "INSERT INTO messages (id,account_id,folder_id,from_address,subject,snippet,body_ref)
             VALUES (?1,?2,?3,'sender@example.com','fixture','',?4)",
            (
                message.to_string(),
                account.to_string(),
                folder.to_string(),
                reference,
            ),
        )
        .unwrap();
    }
    for (kind, payload, status) in [
        ("move", serde_json::json!({"message_id": moved}), "done"),
        (
            "copy",
            serde_json::json!({"new_message_id": copied}),
            "done",
        ),
        (
            "copy",
            serde_json::json!({"new_message_id": pending}),
            "pending",
        ),
        (
            "copy",
            serde_json::json!({"new_message_id": duplicate}),
            "done",
        ),
    ] {
        conn.execute(
            "INSERT INTO outbox_operations (id, account_id, op_kind, payload_json, status)
             VALUES (?1,?2,?3,?4,?5)",
            (
                Uuid::new_v4().to_string(),
                account.to_string(),
                kind,
                payload.to_string(),
                status,
            ),
        )
        .unwrap();
    }
    drop(conn);

    let store = MailboxStore::open(&db_path).expect("migrate from v49");
    assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(
        store.ews_item_id(original).unwrap().as_deref(),
        Some("confirmed")
    );
    assert_eq!(store.ews_item_id(duplicate).unwrap(), None);
    assert_eq!(
        store.ews_item_id(moved).unwrap().as_deref(),
        Some("after-move")
    );
    assert_eq!(
        store.ews_item_id(copied).unwrap().as_deref(),
        Some("after-copy")
    );
    assert_eq!(store.ews_item_id(pending).unwrap(), None);
    assert_cached_ews_identity_can_be_rebound(&store, account, cached);
}

fn assert_cached_ews_identity_can_be_rebound(store: &MailboxStore, account: Uuid, cached: Uuid) {
    assert_eq!(store.ews_item_id(cached).unwrap(), None);
    assert_eq!(
        store
            .local_message_id_for_ews_item(account, "cached-item")
            .unwrap(),
        Some(cached)
    );
    store.set_ews_item_id(cached, "new-item").unwrap();
    assert_eq!(
        store.message_body_ref(cached).unwrap().as_deref(),
        Some("messages/cached.eml")
    );
    assert_eq!(
        store
            .local_message_id_for_ews_item(account, "cached-item")
            .unwrap(),
        None
    );
    assert_eq!(
        store
            .local_message_id_for_ews_item(account, "new-item")
            .unwrap(),
        Some(cached)
    );
    assert_eq!(
        store
            .local_message_id_for_ews_item(Uuid::new_v4(), "new-item")
            .unwrap(),
        None
    );
}

#[test]
fn upgrade_from_v41_adds_v42_columns_indexes_triggers_and_cleans_search_orphans() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("mailbox.sqlite");
    {
        let store = MailboxStore::open(&db_path).expect("storage opens");
        assert_eq!(store.schema_version().expect("version"), SCHEMA_VERSION);
    }

    super::legacy_search::rewrite(&db_path, 41);
    // 降回 v41 状态：移除 v42 新增列与索引，并注入一条 search_message_rows 孤儿记录。
    {
        let conn = rusqlite::Connection::open(&db_path).expect("raw conn");
        conn.execute_batch(
            "DROP INDEX IF EXISTS idx_messages_rfc_mid;
             DROP INDEX IF EXISTS idx_messages_rfc_thread_nocase;
             DROP INDEX IF EXISTS idx_messages_thread_subject;
             DROP INDEX IF EXISTS idx_messages_thread_reply;
             DROP TABLE IF EXISTS thread_reference_edges;
             DROP INDEX IF EXISTS idx_messages_snoozed;
             DROP INDEX IF EXISTS idx_messages_category;
             ALTER TABLE messages DROP COLUMN rfc_message_id;
             ALTER TABLE messages DROP COLUMN in_reply_to;
             ALTER TABLE messages DROP COLUMN references_ids;
             ALTER TABLE messages DROP COLUMN snoozed_until_epoch;
             ALTER TABLE messages DROP COLUMN snooze_return_folder_id;
             ALTER TABLE messages DROP COLUMN category_bucket;
             ALTER TABLE messages DROP COLUMN sub_kind;
             ALTER TABLE messages DROP COLUMN category_source;
             ALTER TABLE messages DROP COLUMN category_override;
             ALTER TABLE messages DROP COLUMN extracted_code;
             ALTER TABLE message_ai_summaries DROP COLUMN category_bucket;
             ALTER TABLE message_ai_summaries DROP COLUMN sub_kind;
             ALTER TABLE message_ai_summaries DROP COLUMN extracted_code;
             DELETE FROM schema_migrations WHERE version >= 42;
             INSERT INTO search_message_rows(fts_rowid, message_id) VALUES (99999, 'orphan-msg-id');",
        )
        .expect("downgrade fixture");
    }

    let store = MailboxStore::open(&db_path).expect("reopen migrates v41 -> v42");
    assert_eq!(store.schema_version().expect("version"), SCHEMA_VERSION);
    assert!(store.is_schema_current().expect("schema current"));

    let conn = rusqlite::Connection::open(&db_path).expect("raw conn");
    for col in [
        "rfc_message_id",
        "in_reply_to",
        "references_ids",
        "snoozed_until_epoch",
        "snooze_return_folder_id",
        "category_bucket",
        "sub_kind",
        "category_source",
        "category_override",
        "extracted_code",
    ] {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('messages') WHERE name=?1",
                [col],
                |row| row.get(0),
            )
            .expect("column probe");
        assert_eq!(count, 1, "messages.{col} must exist after v42 migration");
    }

    for col in ["category_bucket", "sub_kind", "extracted_code"] {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('message_ai_summaries') WHERE name=?1",
                [col],
                |row| row.get(0),
            )
            .expect("ai column probe");
        assert_eq!(
            count, 1,
            "message_ai_summaries.{col} must exist after v42 migration"
        );
    }

    for idx in [
        "idx_messages_rfc_mid",
        "idx_messages_snoozed",
        "idx_messages_category",
    ] {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name=?1",
                [idx],
                |row| row.get(0),
            )
            .expect("index probe");
        assert_eq!(count, 1, "{idx} must exist after v42 migration");
    }

    let orphan_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM search_message_rows WHERE message_id='orphan-msg-id'",
            [],
            |row| row.get(0),
        )
        .expect("orphan probe");
    assert_eq!(
        orphan_count, 0,
        "v42 migration must clean orphan search_message_rows"
    );
}

#[test]
fn rejects_future_schema_without_mutating_database() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("future.sqlite");
    let connection = rusqlite::Connection::open(&path).expect("open");
    connection
        .execute_batch(
            "CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY);
         CREATE TABLE future_data(value TEXT NOT NULL);
         INSERT INTO future_data VALUES ('preserved');",
        )
        .expect("future schema");
    connection
        .execute(
            "INSERT INTO schema_migrations VALUES (?1)",
            [SCHEMA_VERSION + 1],
        )
        .expect("future version");
    for result in [
        MailboxStore::open(&path),
        MailboxStore::open_read_only(&path),
    ] {
        let error = result.err().expect("future schema must be rejected");
        assert!(error.to_string().contains("DATABASE_SCHEMA_TOO_NEW"));
    }
    let journal: String = connection
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .expect("journal mode");
    let value: String = connection
        .query_row("SELECT value FROM future_data", [], |row| row.get(0))
        .expect("future data");
    assert_eq!(journal, "delete");
    assert_eq!(value, "preserved");
}
