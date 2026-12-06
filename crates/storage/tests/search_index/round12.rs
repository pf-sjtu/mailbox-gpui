use super::*;
use mailbox_storage::CachedSearchPositions;
use rusqlite::Connection;

#[test]
fn round12_last_migration_batch_registers_space_reclamation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("upgrade.sqlite");
    let store = MailboxStore::open(&path).unwrap();
    let (_, _, mail) = seed_message(&store, "Dispatch", "pending retry");
    store
        .index_message_content(mail.id, "Alice", "", &mail.subject, &mail.snippet, "")
        .unwrap();
    drop(store);
    legacy_search::rewrite(&path, 52);
    let store = MailboxStore::open(&path).unwrap();
    let db = Connection::open(&path).unwrap();
    let pending = || {
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM startup_repair_progress
             WHERE kind='search_v54_reclaim' AND completed=0)",
            [],
            |row| row.get::<_, bool>(0),
        )
        .unwrap()
    };
    assert!(!pending());
    while let Some(batch) = store.next_search_position_batch(16).unwrap() {
        let cached: Vec<_> = batch
            .messages
            .iter()
            .map(|_| CachedSearchPositions::default())
            .collect();
        store.commit_search_position_batch(&batch, &cached).unwrap();
    }
    assert!(pending(), "迁移释放旧索引后应登记物理空间回收");
}

#[test]
fn round12_readonly_search_retains_both_hits_when_one_payload_is_corrupt() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("corrupt.sqlite");
    let store = MailboxStore::open(&path).unwrap();
    let (_, _, good) = seed_message(&store, "Good", "delivery pending");
    let (_, _, damaged) = seed_message(&store, "Damaged", "delivery pending");
    for mail in [&good, &damaged] {
        store
            .index_message_content(mail.id, "Alice", "", &mail.subject, &mail.snippet, "")
            .unwrap();
    }
    let db = Connection::open(&path).unwrap();
    db.execute(
        "UPDATE search_message_rows SET payload=x'4d42585a01' WHERE message_id=?1",
        [damaged.id.to_string()],
    )
    .unwrap();
    let reader = MailboxStore::open_read_only(&path).unwrap();
    let query = parse_advanced_search_syntax("delivery");
    assert_eq!(reader.count_search_messages(&query).unwrap(), 2);
    let page = reader
        .search_message_results_after(&query, 2, None)
        .unwrap();
    assert_eq!(page.len(), 2);
    let bad_hit = page
        .iter()
        .find(|row| row.envelope.id == damaged.id)
        .unwrap();
    assert!(bad_hit.hit_fields.is_empty());
    assert!(bad_hit.snippet_highlight.is_empty());
    assert!(bad_hit.envelope.snippet.is_empty());
    assert_eq!(
        store.message_envelope(damaged.id).unwrap().snippet,
        damaged.snippet
    );
    let good_hit = page.iter().find(|row| row.envelope.id == good.id).unwrap();
    assert_eq!(good_hit.hit_fields, [SearchHitField::Body]);
}

#[tokio::test]
async fn round12_search_worker_queues_damage_for_rebuild_without_losing_unknown_keywords() {
    let dir = tempfile::tempdir().unwrap();
    let paths = mailbox_core::AppPaths::from_config_dir(dir.path());
    let path = paths.database_file();
    let database = mailbox_storage::DbService::open_app(&paths).unwrap();
    let damaged = database
        .write(|store| {
            let (_, _, mail) = seed_message(store, "Damaged notice", "delivery pending");
            store.index_message_content(
                mail.id,
                "Alice",
                "",
                &mail.subject,
                "delivery unsummarizedtoken",
                "",
            )?;
            Ok(mail.id)
        })
        .await
        .unwrap();
    let db = Connection::open(&path).unwrap();
    db.execute(
        "UPDATE search_message_rows SET payload=x'4d42585a01' WHERE message_id=?1",
        [damaged.to_string()],
    )
    .unwrap();
    let search = |store: &MailboxStore| {
        store.search_message_results_after(
            &parse_advanced_search_syntax("unsummarizedtoken"),
            2,
            None,
        )
    };
    let page = database.read_search(search).await.unwrap();
    assert_eq!(page[0].envelope.id, damaged);
    assert!(page[0].hit_fields.is_empty());
    assert!(database.has_search_damage());
    database
        .write(move |store| {
            let candidates = store.damaged_search_documents(16)?;
            assert_eq!(candidates.len(), 1);
            assert_eq!(candidates[0].id, damaged);
            store.repair_damaged_search_document(&candidates[0], &CachedSearchPositions::default())
        })
        .await
        .unwrap();
    assert!(!database.has_search_damage());
    let page = database.read_search(search).await.unwrap();
    assert_eq!(
        page[0].envelope.id, damaged,
        "正文原件缺失时保留既有 FTS 命中"
    );
    let count = database
        .read_search(|store| {
            let page = store.search_message_results_after(
                &parse_advanced_search_syntax("delivery"),
                2,
                None,
            )?;
            assert_eq!(page[0].hit_fields, [SearchHitField::Body]);
            Ok(page.len())
        })
        .await
        .unwrap();
    assert_eq!(count, 1);

    db.execute(
        "UPDATE search_message_rows SET payload=x'4d42585a01' WHERE message_id=?1",
        [damaged.to_string()],
    )
    .unwrap();
    database.read_search(search).await.unwrap();
    database
        .write(|store| {
            let candidate = store.damaged_search_documents(16)?.pop().unwrap();
            store.repair_damaged_search_document(
                &candidate,
                &CachedSearchPositions {
                    body: Some("delivery fixedkeyword".into()),
                    recipients: Some("Board Member <board@example.test>".into()),
                    attachment_names: Some("Report.pdf".into()),
                },
            )
        })
        .await
        .unwrap();
    assert!(database.read_search(search).await.unwrap().is_empty());
    let page = database
        .read_search(|store| {
            store.search_message_results_after(
                &parse_advanced_search_syntax("fixedkeyword"),
                2,
                None,
            )
        })
        .await
        .unwrap();
    assert_eq!(page[0].hit_fields, [SearchHitField::Body]);
    assert!(!database.has_search_damage());
}
