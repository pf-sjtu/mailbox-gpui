//! WAL checkpoint busy 语义：有读者占用 WAL 时不得报告成功。
use mailbox_storage::MailboxStore;
use rusqlite::Connection;

#[test]
fn bundled_sqlite_includes_wal_reset_fix() {
    assert!(
        rusqlite::version_number() >= 3_051_003,
        "bundled SQLite {} precedes the WAL reset fix",
        rusqlite::version()
    );
}

#[test]
fn checkpoint_reports_busy_while_reader_holds_wal_then_succeeds() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db_path = dir.path().join("mailbox.sqlite");
    let store = MailboxStore::open(&db_path).expect("store opens");
    // 迁移已写入 WAL；读者在此快照上开启读事务。
    let reader = Connection::open(&db_path).expect("reader opens");
    reader.execute_batch("BEGIN").expect("begin read");
    let _: i64 = reader
        .query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| {
            row.get(0)
        })
        .expect("reader reads");

    let started = std::time::Instant::now();
    let busy = store.wal_checkpoint_truncate().expect("checkpoint runs");
    assert!(
        busy.busy,
        "active reader must make TRUNCATE checkpoint busy"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(1),
        "manual checkpoint must not wait for an active reader"
    );

    reader.execute_batch("COMMIT").expect("end read");
    let done = store.wal_checkpoint_truncate().expect("checkpoint runs");
    assert!(done.completed());
    assert_eq!(done.log_frames, 0, "TRUNCATE resets the WAL");
}

#[test]
fn passive_reports_incomplete_frames_when_reader_pins_an_older_snapshot() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db_path = dir.path().join("mailbox.sqlite");
    let store = MailboxStore::open(&db_path).expect("store opens");
    let writer = Connection::open(&db_path).expect("writer opens");
    writer
        .execute_batch("CREATE TABLE sample(value INTEGER); INSERT INTO sample VALUES (1);")
        .unwrap();
    let reader = Connection::open(&db_path).expect("reader opens");
    reader.execute_batch("BEGIN").unwrap();
    let count = || {
        reader.query_row("SELECT count(*) FROM sample", [], |row| {
            row.get::<_, u32>(0)
        })
    };
    assert_eq!(count().unwrap(), 1);
    writer.execute("INSERT INTO sample VALUES (2)", []).unwrap();

    let pending = store.wal_checkpoint_passive().expect("passive checkpoint");
    assert!(pending.log_frames > pending.checkpointed_frames);
    assert!(!pending.completed());
    assert_eq!(count().unwrap(), 1);
    reader.execute_batch("COMMIT").unwrap();
    assert!(store.wal_checkpoint_passive().unwrap().completed());
    assert_eq!(count().unwrap(), 2);
}
