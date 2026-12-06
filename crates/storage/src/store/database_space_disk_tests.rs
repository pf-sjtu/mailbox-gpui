use super::*;
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use std::{
    collections::BTreeSet,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

const PASSPHRASE: &str = "round14-synthetic-passphrase";

#[test]
fn round14_keyed_vacuum_uses_memory_without_a_scratch_directory() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("encrypted.sqlite");
    let store = MailboxStore::open_encrypted(&path, PASSPHRASE).unwrap();
    assert_eq!(pragma_u64(&store.conn, "temp_store").unwrap(), 2);
    run_vacuum_with_temp_check(&store, &path, "MEMORY");
    drop(store);

    assert!(MailboxStore::open_read_only(&path).is_err());
    let store = MailboxStore::open_encrypted(&path, PASSPHRASE).unwrap();
    let mut cipher_check = store.conn.prepare("PRAGMA cipher_integrity_check").unwrap();
    assert_eq!(cipher_check.column_count(), 1);
    assert!(cipher_check.query([]).unwrap().next().unwrap().is_none());
    assert_eq!(
        store
            .conn
            .pragma_query_value(None, "integrity_check", |row| row.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
    assert_eq!(
        store
            .conn
            .query_row("SELECT count(*) FROM filler", [], |row| row
                .get::<_, u64>(0))
            .unwrap(),
        4_800
    );
}

#[test]
fn round14_unkeyed_vacuum_uses_scoped_file_storage() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("plain.sqlite");
    let store = MailboxStore::open(&path).unwrap();
    run_vacuum_with_temp_check(&store, &path, "FILE");
}

fn entries(dir: &Path) -> BTreeSet<std::ffi::OsString> {
    dir.read_dir()
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect()
}

fn run_vacuum_with_temp_check(store: &MailboxStore, path: &Path, expected: &str) {
    store
        .conn
        .execute_batch(
            "CREATE TABLE filler(id INTEGER PRIMARY KEY, payload BLOB);
             WITH RECURSIVE n(x) AS (VALUES(1) UNION ALL SELECT x+1 FROM n WHERE x<6000)
             INSERT INTO filler SELECT x, zeroblob(3200) FROM n;
             DELETE FROM filler WHERE id%5=0;",
        )
        .unwrap();
    schedule(&store.conn).unwrap();
    set_stage(&store.conn, "vacuum").unwrap();
    let before = pragma_u64(&store.conn, "temp_store").unwrap();
    let cache_size = || {
        store
            .conn
            .pragma_query_value(None, "cache_size", |row| row.get::<_, i64>(0))
            .unwrap()
    };
    let cache_before = cache_size();
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let pragmas = recorded.clone();
    store
        .conn
        .authorizer(Some(move |ctx: AuthContext<'_>| {
            if let AuthAction::Pragma {
                pragma_name,
                pragma_value: Some(value),
            } = ctx.action
            {
                pragmas
                    .lock()
                    .unwrap()
                    .push((pragma_name.to_owned(), value.to_owned()));
            }
            Authorization::Allow
        }))
        .unwrap();

    let scratch_parent = path.parent().unwrap().to_path_buf();
    let before_entries = entries(&scratch_parent);
    let observed = Arc::new(AtomicBool::new(false));
    let probe = observed.clone();
    let outcome = store
        .maintain_database_space(path, move || {
            if entries(&scratch_parent) != before_entries {
                probe.store(true, Ordering::Relaxed);
            }
            false
        })
        .unwrap();
    assert!(matches!(
        outcome,
        DatabaseSpaceOutcome::Reclaimed {
            vacuum_elapsed: Some(_)
        }
    ));
    let recorded = recorded.lock().unwrap();
    let temp_settings: Vec<_> = recorded
        .iter()
        .filter_map(|(name, value)| (name == "temp_store").then_some(value.as_str()))
        .collect();
    assert_eq!(temp_settings, [expected, &before.to_string()]);
    assert!(recorded.contains(&("cache_size".to_owned(), "-8192".to_owned())));
    assert_eq!(observed.load(Ordering::Relaxed), expected == "FILE");
    assert!(
        entries(path.parent().unwrap())
            .iter()
            .all(|name| { !name.to_string_lossy().starts_with(".mailbox-vacuum-") })
    );
    assert_eq!(pragma_u64(&store.conn, "temp_store").unwrap(), before);
    assert_eq!(cache_size(), cache_before);
}
