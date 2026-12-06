//! FTS 行映射迁移与原子更新回归。
use mailbox_storage::MailboxStore;
#[path = "support/legacy_search.rs"]
mod legacy_search;

#[test]
fn current_schema_has_indexed_fts_row_lookup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mail.sqlite");
    let _store = MailboxStore::open(&path).unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    let exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='search_message_rows')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        exists,
        "FTS mutations need an indexed message-to-row lookup"
    );
}

#[test]
fn legacy_rows_are_mapped_and_deleted_by_indexed_lookup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy.sqlite");
    drop(MailboxStore::open(&path).unwrap());
    legacy_search::rewrite(&path, 40);
    let legacy_msg_id = "33333333-3333-3333-3333-333333333333";
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(
        "DROP TRIGGER search_message_rows_delete; DROP TABLE search_message_rows;
        DELETE FROM schema_migrations WHERE version > 40;
        INSERT INTO accounts(id,email,display_name,protocol,auth_type,status) VALUES('11111111-1111-1111-1111-111111111111','a@b.c','A','imap_smtp','app_password','active');
        INSERT INTO folders(id,account_id,name,path) VALUES('22222222-2222-2222-2222-222222222222','11111111-1111-1111-1111-111111111111','Inbox','INBOX');
        INSERT INTO messages(id,account_id,folder_id,from_address,subject,snippet) VALUES('33333333-3333-3333-3333-333333333333','11111111-1111-1111-1111-111111111111','22222222-2222-2222-2222-222222222222','a@b.c','old','');
        INSERT INTO search_index(message_id,subject) VALUES('33333333-3333-3333-3333-333333333333','old');",
    )
    .unwrap();
    drop(conn);
    drop(MailboxStore::open(&path).unwrap());
    let conn = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM search_index_legacy", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        conn.query_row(
            "SELECT COUNT(*) FROM search_message_rows WHERE message_id=?1",
            [legacy_msg_id],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
    conn.execute(
        "DELETE FROM search_message_rows WHERE message_id=?1",
        [legacy_msg_id],
    )
    .unwrap();
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM search_index_legacy", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}
