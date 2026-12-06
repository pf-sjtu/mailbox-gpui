//! 第十四轮隔离 Debug 探针，由 measure_vacuum.py 临时编入测试目标。
use mailbox_storage::{DatabaseSpaceOutcome, MailboxStore};
use rusqlite::{Connection, limits::Limit};
use std::{
    io::{self, Write as _},
    path::Path,
    time::Instant,
};

const KEY: &str = "round13-synthetic-passphrase";
const CORPUS: &str = "
    CREATE TABLE filler(id INTEGER PRIMARY KEY,payload BLOB);
    WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<24576)
    INSERT INTO filler SELECT x, zeroblob(3200) FROM n;
    DELETE FROM filler WHERE id%5=0;";
const TASK: &str = "
    INSERT INTO startup_repair_progress(kind,cursor,completed)
    VALUES('search_v54_reclaim','',0);";

fn open(path: &Path, encrypted: bool) -> MailboxStore {
    if encrypted {
        MailboxStore::open_encrypted(path, KEY)
    } else {
        MailboxStore::open(path)
    }
    .unwrap()
}

fn keyed(conn: Connection, encrypted: bool) -> Connection {
    if encrypted {
        conn.pragma_update(None, "key", KEY).unwrap();
        conn.pragma_update(None, "temp_store", "MEMORY").unwrap();
    }
    conn
}

fn handshake(message: &str) {
    println!("\n{message}");
    io::stdout().flush().unwrap();
    assert_ne!(io::stdin().read_line(&mut String::new()).unwrap(), 0);
}

fn generate(path: &Path, encrypted: bool, route: &str) {
    if route == "incremental" {
        let conn = keyed(Connection::open(path).unwrap(), encrypted);
        conn.execute_batch("PRAGMA auto_vacuum=INCREMENTAL; VACUUM;")
            .unwrap();
    }
    drop(open(path, encrypted));
    let conn = keyed(Connection::open(path).unwrap(), encrypted);
    conn.execute_batch(CORPUS).unwrap();
    if route != "incremental" && route != "none" {
        conn.execute_batch(TASK).unwrap();
    }
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
        .unwrap();
}

fn pragma(conn: &Connection, name: &str) -> u64 {
    conn.pragma_query_value(None, name, |row| row.get(0))
        .unwrap()
}

fn full(path: &Path, store: &MailboxStore) -> String {
    let DatabaseSpaceOutcome::Reclaimed {
        vacuum_elapsed: Some(vacuum),
    } = store.maintain_database_space(path, || false).unwrap()
    else {
        panic!("expected complete VACUUM")
    };
    format!("vacuum_ms={}", vacuum.as_millis())
}

fn incremental(path: &Path, store: &MailboxStore) -> String {
    let mut rounds = 0;
    loop {
        match store.maintain_database_space(path, || false).unwrap() {
            DatabaseSpaceOutcome::Unchanged => break,
            DatabaseSpaceOutcome::Incremental => rounds += 1,
            outcome => panic!("unexpected incremental maintenance outcome: {outcome:?}"),
        }
        assert!(rounds <= 200);
    }
    format!("rounds={rounds}")
}

fn reduced_cache(conn: &Connection, cache_kib: i64) -> String {
    conn.execute_batch(
        "
        PRAGMA wal_checkpoint(TRUNCATE);
        INSERT INTO search_index(search_index) VALUES('optimize');
        PRAGMA wal_checkpoint(TRUNCATE);
    ",
    )
    .unwrap();
    let vacuum = Instant::now();
    conn.pragma_update(None, "cache_size", -cache_kib).unwrap();
    conn.pragma_update(None, "auto_vacuum", "INCREMENTAL")
        .unwrap();
    conn.set_limit(Limit::SQLITE_LIMIT_WORKER_THREADS, 0)
        .unwrap();
    mailbox_sqlite_vacuum::vacuum(conn, None).unwrap();
    let vacuum_ms = vacuum.elapsed().as_millis();
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
        .unwrap();
    format!("vacuum_ms={vacuum_ms} cache_kib={cache_kib}")
}

#[test]
fn round14_vacuum_probe() {
    let path = std::env::var_os("MAILBOX_R14_PROBE_PATH").expect("isolated path required");
    let path = Path::new(&path);
    assert_eq!(
        std::env::temp_dir(),
        path.parent().unwrap().with_file_name("temp")
    );
    let route = std::env::var("MAILBOX_R14_PROBE_ROUTE").unwrap();
    let encrypted = route != "plain";
    if std::env::var("MAILBOX_R14_PROBE_PHASE").unwrap() == "generate" {
        generate(path, encrypted, &route);
        return;
    }
    let before = std::fs::metadata(path).unwrap().len();
    let snapshot = keyed(Connection::open(path).unwrap(), encrypted);
    let mode = pragma(&snapshot, "auto_vacuum");
    let free = pragma(&snapshot, "freelist_count");
    drop(snapshot);

    let cache = route
        .strip_prefix("cache-")
        .map(|value| value.parse::<i64>().unwrap());
    let store = cache.is_none().then(|| open(path, encrypted));
    let alternate = cache.map(|_| {
        let conn = keyed(mailbox_sqlite_vacuum::open(path).unwrap(), encrypted);
        assert_eq!(pragma(&conn, "temp_store"), 2);
        conn
    });
    handshake(&format!(
        "READY before_bytes={before} auto_vacuum={mode} free_pages={free}"
    ));
    let started = Instant::now();
    let result = match route.as_str() {
        "plain" | "cipher" => full(path, store.as_ref().unwrap()),
        "none" | "incremental" => incremental(path, store.as_ref().unwrap()),
        _ => reduced_cache(alternate.as_ref().unwrap(), cache.unwrap()),
    };
    handshake(&format!(
        "DONE total_ms={} {result}",
        started.elapsed().as_millis()
    ));
    drop(store);
    drop(alternate);
    let after = std::fs::metadata(path).unwrap().len();
    assert_eq!(MailboxStore::looks_like_plaintext_sqlite(path), !encrypted);
    if encrypted {
        assert!(MailboxStore::open_read_only(path).is_err());
    }
    drop(open(path, encrypted));
    let conn = keyed(Connection::open(path).unwrap(), encrypted);
    let rows: u64 = conn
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
    let mode_after = pragma(&conn, "auto_vacuum");
    let free_after = pragma(&conn, "freelist_count");
    let wal = path.with_file_name("probe.sqlite-wal");
    let wal_bytes = std::fs::metadata(wal).map_or(0, |meta| meta.len());
    assert_eq!(wal_bytes, 0);
    println!(
        "CHECK after_bytes={after} auto_vacuum={mode_after} free_pages={free_after} wal_bytes={wal_bytes} rows={rows} integrity={integrity} cipher_integrity={cipher_integrity}"
    );
}
