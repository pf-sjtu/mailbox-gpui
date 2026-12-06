//! r12 同口径的合成 SQLite/SQLCipher VACUUM 夹具，由 measure_vacuum.py 运行。
use mailbox_storage::{DatabaseSpaceOutcome, MailboxStore};
use rusqlite::Connection;
use std::{
    io::{self, Write as _},
    path::Path,
    time::Instant,
};

const KEY: &str = "round13-synthetic-passphrase";

fn open(path: &Path, encrypted: bool) -> MailboxStore {
    if encrypted {
        MailboxStore::open_encrypted(path, KEY)
    } else {
        MailboxStore::open(path)
    }
    .unwrap()
}

fn raw(path: &Path, encrypted: bool) -> Connection {
    let conn = Connection::open(path).unwrap();
    if encrypted {
        conn.pragma_update(None, "key", KEY).unwrap();
    }
    conn
}

fn handshake(message: &str) {
    println!("\n{message}");
    io::stdout().flush().unwrap();
    assert_ne!(io::stdin().read_line(&mut String::new()).unwrap(), 0);
}

#[test]
fn round13_vacuum_probe() {
    let Some(path) = std::env::var_os("MAILBOX_R13_PROBE_PATH") else {
        return;
    };
    let path = Path::new(&path);
    let encrypted = std::env::var("MAILBOX_R13_PROBE_KIND").unwrap() == "cipher";
    if std::env::var("MAILBOX_R13_PROBE_PHASE").unwrap() == "generate" {
        drop(open(path, encrypted));
        raw(path, encrypted)
            .execute_batch(
                "CREATE TABLE filler(id INTEGER PRIMARY KEY,payload BLOB);
             WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<24576)
             INSERT INTO filler SELECT x, zeroblob(3200) FROM n;
             DELETE FROM filler WHERE id%5=0;
             INSERT INTO startup_repair_progress(kind,cursor,completed)
             VALUES('search_v54_reclaim','',0);
             PRAGMA wal_checkpoint(TRUNCATE);",
            )
            .unwrap();
        return;
    }
    let store = open(path, encrypted);
    let before = std::fs::metadata(path).unwrap().len();
    handshake(&format!("READY before_bytes={before}"));
    let started = Instant::now();
    let DatabaseSpaceOutcome::Reclaimed {
        vacuum_elapsed: Some(vacuum),
    } = store.maintain_database_space(path, || false).unwrap()
    else {
        panic!("expected complete VACUUM")
    };
    handshake(&format!(
        "DONE total_ms={} vacuum_ms={}",
        started.elapsed().as_millis(),
        vacuum.as_millis()
    ));
    drop(store);
    let after = std::fs::metadata(path).unwrap().len();
    assert_eq!(MailboxStore::looks_like_plaintext_sqlite(path), !encrypted);
    if encrypted {
        assert!(MailboxStore::open_read_only(path).is_err());
    }
    drop(open(path, encrypted));
    let conn = raw(path, encrypted);
    let rows: i64 = conn
        .query_row("SELECT count(*) FROM filler", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 19_661);
    let integrity: String = conn
        .pragma_query_value(None, "integrity_check", |row| row.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
    let cipher_integrity = if encrypted {
        let mut check = conn.prepare("PRAGMA cipher_integrity_check").unwrap();
        assert_eq!(check.column_count(), 1);
        assert!(check.query([]).unwrap().next().unwrap().is_none());
        "ok (zero errors)"
    } else {
        "n/a"
    };
    let scratch_dirs = path
        .parent()
        .unwrap()
        .read_dir()
        .unwrap()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .count();
    assert_eq!(scratch_dirs, 0);
    println!(
        "CHECK after_bytes={after} rows={rows} integrity={integrity} cipher_integrity={cipher_integrity} scratch_dirs={scratch_dirs}"
    );
}
