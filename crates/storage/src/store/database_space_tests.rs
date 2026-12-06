use super::*;
use crate::DbService;
use mailbox_core::AppPaths;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
    mpsc,
};

fn fixture(path: &Path, mode: u64) -> MailboxStore {
    let store = MailboxStore::open(path).unwrap();
    if mode != 0 {
        store.conn.pragma_update(None, "auto_vacuum", mode).unwrap();
        store.conn.execute_batch("VACUUM").unwrap();
    }
    store
        .conn
        .execute_batch(
            "CREATE TABLE filler(id INTEGER PRIMARY KEY, payload BLOB);
         WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<5000)
         INSERT INTO filler SELECT x, zeroblob(1600) FROM n;
         DELETE FROM filler WHERE id%3<>0;",
        )
        .unwrap();
    schedule(&store.conn).unwrap();
    assert!(store.wal_checkpoint_truncate().unwrap().completed());
    store
}

fn assert_healthy(store: &MailboxStore) {
    assert_eq!(
        store
            .conn
            .pragma_query_value(None, "quick_check", |row| row.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
    assert_eq!(
        store
            .conn
            .query_row("SELECT count(*) FROM filler", [], |row| row
                .get::<_, u64>(0))
            .unwrap(),
        1666
    );
}

#[test]
fn round12_insufficient_space_defers_then_reclaims_and_enables_incremental() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.sqlite");
    let store = fixture(&path, 0);
    let before = std::fs::metadata(&path).unwrap().len();
    let pages = pragma_u64(&store.conn, "page_count").unwrap();
    let free = pragma_u64(&store.conn, "freelist_count").unwrap();
    assert!(free > 0);
    assert_eq!(
        store
            .maintain_space_with(&path, || false, || Ok(0))
            .unwrap(),
        DatabaseSpaceOutcome::InsufficientSpace {
            required_bytes: 2 * before,
            available_bytes: 0
        }
    );
    assert_eq!(std::fs::metadata(&path).unwrap().len(), before);
    assert_eq!(pragma_u64(&store.conn, "auto_vacuum").unwrap(), 0);
    assert_eq!(query_task(&store.conn).unwrap().as_deref(), Some(""));
    assert!(matches!(
        store.maintain_database_space(&path, || false).unwrap(),
        DatabaseSpaceOutcome::Reclaimed {
            vacuum_elapsed: Some(_)
        }
    ));
    assert!(std::fs::metadata(&path).unwrap().len() < before);
    assert!(pragma_u64(&store.conn, "page_count").unwrap() < pages);
    assert_eq!(pragma_u64(&store.conn, "freelist_count").unwrap(), 0);
    assert_healthy(&store);
    drop(store);

    let store = MailboxStore::open(&path).unwrap();
    assert_eq!(pragma_u64(&store.conn, "auto_vacuum").unwrap(), 2);
    assert!(query_task(&store.conn).unwrap().is_none());
    store
        .conn
        .execute_batch("DELETE FROM filler WHERE id>3;")
        .unwrap();
    let free = pragma_u64(&store.conn, "freelist_count").unwrap();
    assert!(free > 256);
    assert_eq!(
        store.maintain_database_space(&path, || false).unwrap(),
        DatabaseSpaceOutcome::Incremental
    );
    assert_eq!(
        pragma_u64(&store.conn, "freelist_count").unwrap(),
        free - 256
    );
}

#[test]
fn round12_interrupted_vacuum_keeps_original_and_retries() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.sqlite");
    let store = fixture(&path, 0);
    // 已完成段合并，确保中断发生在 VACUUM 本身。
    set_stage(&store.conn, "vacuum").unwrap();
    let before = std::fs::metadata(&path).unwrap().len();
    let calls = Arc::new(AtomicUsize::new(0));
    let probe = calls.clone();
    assert_eq!(
        store
            .maintain_space_with(
                &path,
                move || probe.fetch_add(1, Ordering::Relaxed) >= 3,
                || Ok(u64::MAX)
            )
            .unwrap(),
        DatabaseSpaceOutcome::Busy
    );
    assert!(
        calls.load(Ordering::Relaxed) >= 4,
        "必须进入 SQLite progress handler"
    );
    assert!(
        dir.path()
            .read_dir()
            .unwrap()
            .flatten()
            .all(|entry| !entry.path().is_dir())
    );
    drop(store);
    let store = MailboxStore::open(&path).unwrap();
    assert_eq!(std::fs::metadata(&path).unwrap().len(), before);
    assert_eq!(pragma_u64(&store.conn, "auto_vacuum").unwrap(), 0);
    assert_eq!(query_task(&store.conn).unwrap().as_deref(), Some("vacuum"));
    assert_healthy(&store);
    assert!(matches!(
        store.maintain_database_space(&path, || false).unwrap(),
        DatabaseSpaceOutcome::Reclaimed {
            vacuum_elapsed: Some(_)
        }
    ));
    assert_healthy(&store);
}

#[test]
fn round12_defers_for_sqlite_writer_and_reader_then_keeps_existing_full_mode() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.sqlite");
    let store = fixture(&path, 1);
    let other = Connection::open(&path).unwrap();
    other.execute_batch("BEGIN IMMEDIATE;").unwrap();
    assert_eq!(
        store.maintain_database_space(&path, || false).unwrap(),
        DatabaseSpaceOutcome::Busy
    );
    other
        .execute_batch("ROLLBACK; BEGIN; SELECT count(*) FROM filler;")
        .unwrap();
    store
        .conn
        .execute_batch("UPDATE filler SET payload=x'01' WHERE id=3;")
        .unwrap();
    assert_eq!(
        store.maintain_database_space(&path, || false).unwrap(),
        DatabaseSpaceOutcome::Busy
    );
    other.execute_batch("ROLLBACK;").unwrap();
    assert!(matches!(
        store.maintain_database_space(&path, || false).unwrap(),
        DatabaseSpaceOutcome::Reclaimed {
            vacuum_elapsed: Some(_)
        }
    ));
    assert_eq!(pragma_u64(&store.conn, "auto_vacuum").unwrap(), 1);
    assert_healthy(&store);
}

#[test]
fn round12_db_service_defers_while_sync_writer_is_active() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(dir.path());
    let path = paths.database_file();
    let store = fixture(&path, 0);
    let database = DbService::open_app(&paths).unwrap();
    let (active_tx, active_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let writer = database.clone();
    let sync = std::thread::spawn(move || {
        writer.write_blocking(move |store| {
            let tx = store.conn.unchecked_transaction().unwrap();
            tx.execute("UPDATE filler SET payload=x'02' WHERE id=3", [])
                .unwrap();
            active_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            tx.commit().unwrap();
            Ok(())
        })
    });
    active_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let outcome = database.maintain_space_when_idle(&store, || false);
    release_tx.send(()).unwrap();
    sync.join().unwrap().unwrap();
    assert_eq!(outcome.unwrap(), DatabaseSpaceOutcome::Busy);
    assert!(matches!(
        database.maintain_space_when_idle(&store, || false).unwrap(),
        DatabaseSpaceOutcome::Reclaimed {
            vacuum_elapsed: Some(_)
        }
    ));
    assert_healthy(&store);
    assert_eq!(
        store
            .conn
            .query_row("SELECT hex(payload) FROM filler WHERE id=3", [], |row| {
                row.get::<_, String>(0)
            })
            .unwrap(),
        "02"
    );
}

#[test]
fn round12_new_foreground_read_interrupts_an_inflight_vacuum() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(dir.path());
    let path = paths.database_file();
    let store = fixture(&path, 0);
    set_stage(&store.conn, "vacuum").unwrap();
    let database = DbService::open_app(&paths).unwrap();
    let reader = database.clone();
    let (start_tx, start_rx) = mpsc::channel();
    let (finished_tx, finished_rx) = mpsc::channel();
    let finished_rx = std::sync::Mutex::new(finished_rx);
    let foreground = std::thread::spawn(move || {
        start_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let count = reader
            .read_blocking(|store| {
                store
                    .conn
                    .query_row("SELECT count(*) FROM filler", [], |row| {
                        row.get::<_, u64>(0)
                    })
                    .map_err(|error| storage_error(&error))
            })
            .unwrap();
        finished_tx.send(count).unwrap();
    });
    let calls = AtomicUsize::new(0);
    let outcome = database.maintain_space_when_idle(&store, move || {
        if calls.fetch_add(1, Ordering::Relaxed) == 3 {
            start_tx.send(()).unwrap();
            assert_eq!(
                finished_rx
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap(),
                1666
            );
        }
        false
    });
    foreground.join().unwrap();
    assert_eq!(outcome.unwrap(), DatabaseSpaceOutcome::Busy);
    assert_eq!(query_task(&store.conn).unwrap().as_deref(), Some("vacuum"));
    assert_healthy(&store);
}

#[cfg(windows)]
#[test]
fn round12_reclaims_physical_file_with_idle_mapped_db_workers() {
    let dir = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(dir.path());
    let path = paths.database_file();
    let store = fixture(&path, 0);
    let before = std::fs::metadata(&path).unwrap().len();
    let database = DbService::open_app(&paths).unwrap();
    for _ in 0..2 {
        database
            .read_blocking(|store| {
                assert_healthy(store);
                Ok(())
            })
            .unwrap();
    }
    database
        .write_blocking(|store| {
            assert_healthy(store);
            Ok(())
        })
        .unwrap();
    assert!(matches!(
        database.maintain_space_when_idle(&store, || false).unwrap(),
        DatabaseSpaceOutcome::Reclaimed {
            vacuum_elapsed: Some(_)
        }
    ));
    let after = std::fs::metadata(&path).unwrap().len();
    assert!(
        after < before,
        "idle worker mappings pinned {after} bytes (before {before})"
    );
    assert_eq!(
        after,
        pragma_u64(&store.conn, "page_count").unwrap()
            * pragma_u64(&store.conn, "page_size").unwrap()
    );
}

#[cfg(windows)]
#[test]
fn round12_external_mapping_retries_physical_checkpoint_without_another_vacuum() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("external.sqlite");
    let store = fixture(&path, 0);
    let reader = MailboxStore::open_read_only(&path).unwrap();
    assert_healthy(&reader);
    let before = std::fs::metadata(&path).unwrap().len();
    assert_eq!(
        store.maintain_database_space(&path, || false).unwrap(),
        DatabaseSpaceOutcome::Busy
    );
    assert_eq!(
        query_task(&store.conn).unwrap().as_deref(),
        Some("checkpoint")
    );
    assert_eq!(std::fs::metadata(&path).unwrap().len(), before);
    drop(reader);
    assert_eq!(
        store.maintain_database_space(&path, || false).unwrap(),
        DatabaseSpaceOutcome::Reclaimed {
            vacuum_elapsed: None
        }
    );
    assert!(std::fs::metadata(&path).unwrap().len() < before);
    assert_healthy(&store);
}

#[test]
fn round12_early_v54_completed_upgrade_is_recovered() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.sqlite");
    let store = fixture(&path, 2);
    store
        .conn
        .execute("DELETE FROM startup_repair_progress WHERE kind=?1", [KIND])
        .unwrap();
    store
        .conn
        .execute(
            "INSERT INTO startup_repair_progress(kind,cursor,completed) VALUES (?1,'',1)",
            [crate::store::search_position_repair::KIND],
        )
        .unwrap();
    assert!(matches!(
        store.maintain_database_space(&path, || false).unwrap(),
        DatabaseSpaceOutcome::Reclaimed {
            vacuum_elapsed: Some(_)
        }
    ));
    assert_eq!(pragma_u64(&store.conn, "auto_vacuum").unwrap(), 2);
    assert!(query_task(&store.conn).unwrap().is_none());
}

#[cfg(feature = "sqlcipher")]
#[test]
fn round12_encrypted_database_compacts_and_reopens_with_cipher_intact() {
    const PASSPHRASE: &str = "round12-synthetic-passphrase";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("encrypted.sqlite");
    let store = MailboxStore::open_encrypted(&path, PASSPHRASE).unwrap();
    store
        .conn
        .execute_batch(
            "CREATE TABLE filler(id INTEGER PRIMARY KEY,payload BLOB);
         WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<5000)
         INSERT INTO filler SELECT x, zeroblob(1600) FROM n;
         DELETE FROM filler WHERE id%3<>0;",
        )
        .unwrap();
    schedule(&store.conn).unwrap();
    assert!(store.wal_checkpoint_truncate().unwrap().completed());
    let before = std::fs::metadata(&path).unwrap().len();
    assert!(matches!(
        store.maintain_database_space(&path, || false).unwrap(),
        DatabaseSpaceOutcome::Reclaimed {
            vacuum_elapsed: Some(_)
        }
    ));
    drop(store);
    assert!(std::fs::metadata(&path).unwrap().len() < before);
    assert!(!MailboxStore::looks_like_plaintext_sqlite(&path));
    assert!(MailboxStore::open_read_only(&path).is_err());
    let store = MailboxStore::open_encrypted(&path, PASSPHRASE).unwrap();
    assert_eq!(pragma_u64(&store.conn, "auto_vacuum").unwrap(), 2);
    assert_healthy(&store);
}
