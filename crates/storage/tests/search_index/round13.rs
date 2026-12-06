use super::*;
use mailbox_storage::{CachedSearchPositions, DbService};
use rusqlite::Connection;

#[test]
fn round13_failed_damage_repair_yields_to_other_candidates_then_retries() {
    let dir = tempfile::tempdir().unwrap();
    let paths = mailbox_core::AppPaths::from_config_dir(dir.path());
    let database = DbService::open_app(&paths).unwrap();
    database
        .write_blocking(|store| {
            for subject in ["First notice", "Second notice"] {
                let (_, _, mail) = seed_message(store, subject, "delivery pending");
                store.index_message_content(mail.id, "Alice", "", subject, &mail.snippet, "")?;
            }
            Ok(())
        })
        .unwrap();
    let conn = Connection::open(paths.database_file()).unwrap();
    conn.execute_batch("UPDATE search_message_rows SET payload=x'4d42585a01';")
        .unwrap();
    let query = parse_advanced_search_syntax("delivery");
    let hits = database
        .read_blocking(move |store| store.search_message_results_after(&query, 2, None))
        .unwrap();
    let ids: Vec<_> = hits.into_iter().map(|hit| hit.envelope.id).collect();
    assert_eq!(ids.len(), 2);
    let first = database
        .write_blocking(|store| Ok(store.damaged_search_documents(1)?.pop().unwrap()))
        .unwrap();
    conn.execute_batch(&format!(
        "CREATE TRIGGER fixture_reject_payload BEFORE UPDATE OF payload ON search_message_rows
        WHEN old.message_id='{}'
        BEGIN SELECT RAISE(ABORT, 'fixture persistent write error'); END;",
        first.id
    ))
    .unwrap();
    database
        .write_blocking(move |store| {
            let error = store
                .repair_damaged_search_document(&first, &CachedSearchPositions::default())
                .unwrap_err();
            assert!(error.to_string().contains("fixture persistent write error"));
            let second = store.damaged_search_documents(1)?.pop().unwrap();
            assert!(ids.contains(&second.id));
            assert_ne!(second.id, first.id);
            store.repair_damaged_search_document(&second, &CachedSearchPositions::default())?;
            let retry = store.damaged_search_documents(1)?.pop().unwrap();
            assert_eq!(retry.id, first.id);
            Ok(())
        })
        .unwrap();
    conn.execute_batch("DROP TRIGGER fixture_reject_payload")
        .unwrap();
    database
        .write_blocking(|store| {
            let retry = store.damaged_search_documents(1)?.pop().unwrap();
            store.repair_damaged_search_document(&retry, &CachedSearchPositions::default())
        })
        .unwrap();
    assert!(!database.has_search_damage());
}
