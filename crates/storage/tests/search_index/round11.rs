use super::*;
use mailbox_storage::CachedSearchPositions;

#[test]
fn round11_phrases_do_not_cross_attachment_elements() {
    assert_element_boundary(
        "pdf March",
        "report.pdf\x1eMarch.xlsx",
        "report.pdf March.xlsx",
        false,
    );
}

#[test]
fn round11_phrases_do_not_cross_recipient_elements() {
    assert_element_boundary(
        "team March",
        "Ops team\x1eMarch review",
        "Ops team March review",
        true,
    );
}

#[test]
fn round11_phrases_do_not_cross_search_columns() {
    let store = MailboxStore::open(":memory:").unwrap();
    let (_, _, split) = seed_message(&store, "Review status", "");
    let (_, _, same) = seed_message(&store, "Review", "");
    for (envelope, body) in [
        (&split, "pending documents"),
        (&same, "status pending documents"),
    ] {
        store
            .index_message_content(envelope.id, "", "", &envelope.subject, body, "")
            .unwrap();
    }
    assert_phrase_results(&store, "status pending", split.id, same.id);
}

fn assert_element_boundary(phrase: &str, separated: &str, same: &str, recipient: bool) {
    let store = MailboxStore::open(":memory:").unwrap();
    let (_, _, split) = seed_message(&store, "Notice", "");
    let (_, _, one) = seed_message(&store, "Notice", "");
    for (id, values) in [(split.id, separated), (one.id, same)] {
        let (recipients, attachments) = if recipient {
            (values, "")
        } else {
            ("", values)
        };
        store
            .index_message_content(id, "", recipients, "Notice", "documents", attachments)
            .unwrap();
    }
    assert_phrase_results(&store, phrase, split.id, one.id);
}

fn assert_phrase_results(store: &MailboxStore, phrase: &str, split: Uuid, same: Uuid) {
    let words = format!("documents {phrase}");
    let query = parse_advanced_search_syntax(&words);
    assert_eq!(
        store.count_search_messages(&query).unwrap(),
        2,
        "普通关键词仍可跨元素求交"
    );
    for (syntax, id) in [
        (format!("\"{phrase}\""), same),
        (format!("documents -\"{phrase}\""), split),
    ] {
        let query = parse_advanced_search_syntax(&syntax);
        let page = store.search_message_results_after(&query, 1, None).unwrap();
        assert_eq!(store.count_search_messages(&query).unwrap(), 1, "{syntax}");
        assert_eq!(page[0].envelope.id, id, "{syntax}");
        assert!(
            store
                .search_message_results_after(&query, 1, page[0].cursor.clone())
                .unwrap()
                .is_empty()
        );
    }
}

#[test]
fn round11_index_does_not_persist_fts_column_text() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("index.sqlite");
    let store = MailboxStore::open(&path).unwrap();
    let (_, _, mail) = seed_message(&store, "Outage notice", "service retry retry");
    store
        .index_message_content(
            mail.id,
            "Alice",
            "Ops Team",
            &mail.subject,
            &mail.snippet,
            "Review.pdf",
        )
        .unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    let text: Option<String> = db
        .query_row("SELECT body FROM search_index WHERE rowid=1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(text, None, "FTS 不保存索引列文本");
    let query = parse_advanced_search_syntax(r#""retry retry""#);
    let rows = store.search_message_results_advanced(&query, 1, 0).unwrap();
    assert_eq!(rows[0].hit_fields, [mailbox_storage::SearchHitField::Body]);
    assert!(!rows[0].snippet_highlight.is_empty());
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "一次升级流程覆盖事务回滚、陈旧批次和重开续跑"
)]
fn round11_v53_upgrade_resumes_and_keeps_legacy_keywords_without_false_phrases() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v53.sqlite");
    let store = MailboxStore::open(&path).unwrap();
    let (account, _, mut message) = seed_message(&store, "Notice", "");
    let [first, second, new] = [1, 2, 3].map(Uuid::from_u128);
    for id in [first, second] {
        message.id = id;
        store.insert_message_envelope(&message).unwrap();
        store
            .index_message_content(
                id,
                "",
                "analyst team\x1eMarch review",
                "Notice",
                "documents retry retry",
                "report.pdf\x1eMarch.xlsx",
            )
            .unwrap();
    }
    store
        .set_message_body_ref(first, "messages/fixture.eml")
        .unwrap();
    drop(store);
    legacy_search::rewrite(&path, 53);
    let old_read = MailboxStore::open_read_only(&path).unwrap();
    assert_eq!(
        old_read
            .count_search_messages(&parse_advanced_search_syntax(r#""pdf March""#))
            .unwrap(),
        2
    );
    drop(old_read);
    let store = MailboxStore::open(&path).unwrap();
    assert_eq!(store.schema_version().unwrap(), 54);
    assert!(store.search_positions_incomplete().unwrap());
    let count = |store: &MailboxStore, syntax| {
        store
            .count_search_messages(&parse_advanced_search_syntax(syntax))
            .unwrap()
    };
    assert_eq!(count(&store, r#""pdf March""#), 0);
    assert_eq!(count(&store, r#"documents -"pdf March""#), 2);
    assert_eq!(count(&store, r#"-"pdf March""#), 3);
    assert_eq!(count(&store, r#""retry retry""#), 2);

    message.id = new;
    store.insert_message_envelope(&message).unwrap();
    store
        .index_message_content(new, "", "", "Notice", "documents", "report.pdf March.xlsx")
        .unwrap();
    assert_eq!(count(&store, "documents"), 3);
    assert_eq!(count(&store, r#""pdf March""#), 1);
    assert_eq!(count(&store, r#"documents -"pdf March""#), 2);
    assert_eq!(count(&store, r#"-"pdf March""#), 3);
    let batch = store.next_search_position_batch(1).unwrap().unwrap();
    assert_eq!(batch.messages[0].0, first.to_string());
    let inputs = [CachedSearchPositions {
        recipients: Some("analyst team March review".to_owned()),
        attachment_names: Some("report.pdf\x1eMarch.xlsx".to_owned()),
        ..Default::default()
    }];
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(
        "CREATE TRIGGER break_progress BEFORE UPDATE ON startup_repair_progress
         WHEN new.cursor<>'' BEGIN SELECT RAISE(ABORT,'test cursor failure'); END;",
    )
    .unwrap();
    assert!(store.commit_search_position_batch(&batch, &inputs).is_err());
    assert_eq!(count(&store, r#""team March""#), 0);
    assert_eq!(
        store
            .next_search_position_batch(1)
            .unwrap()
            .unwrap()
            .messages,
        batch.messages
    );
    db.execute_batch("DROP TRIGGER break_progress").unwrap();
    drop(db);
    assert_eq!(
        store.commit_search_position_batch(&batch, &inputs).unwrap(),
        1
    );
    assert_eq!(
        store.commit_search_position_batch(&batch, &inputs).unwrap(),
        0
    );
    assert_eq!(count(&store, r#""team March""#), 1);
    drop(store);

    let store = MailboxStore::open(&path).unwrap();
    let batch = store.next_search_position_batch(1).unwrap().unwrap();
    assert_eq!(batch.messages, [(second.to_string(), None)]);
    store
        .commit_search_position_batch(&batch, &[CachedSearchPositions::default()])
        .unwrap();
    let end = store.next_search_position_batch(1).unwrap().unwrap();
    assert!(end.messages.is_empty());
    store.commit_search_position_batch(&end, &[]).unwrap();
    assert!(store.next_search_position_batch(1).unwrap().is_none());
    assert!(store.search_positions_incomplete().unwrap());
    assert_eq!(count(&store, "to:March filename:report"), 2);
    assert_eq!(count(&store, r#""retry retry""#), 2);
    assert_eq!(count(&store, r#""pdf March""#), 1);
    store
        .upsert_search_document_full(
            account.id,
            second,
            "Ops team\x1eMarch review",
            "",
            "report.pdf\x1eMarch.xlsx",
        )
        .unwrap();
    assert!(!store.search_positions_incomplete().unwrap());
    assert_eq!(count(&store, r#""team March""#), 1);
    assert_eq!(count(&store, r#""pdf March""#), 1);
}

#[test]
fn round11_migration_wraps_to_imported_rows_behind_cursor() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("import.sqlite");
    let store = MailboxStore::open(&path).unwrap();
    let (_, _, mut message) = seed_message(&store, "Notice", "");
    message.id = Uuid::from_u128(2);
    store.insert_message_envelope(&message).unwrap();
    store
        .index_message_content(message.id, "", "", "Notice", "firsttoken", "")
        .unwrap();
    drop(store);
    legacy_search::rewrite(&path, 53);

    let store = MailboxStore::open(&path).unwrap();
    let first = store.next_search_position_batch(1).unwrap().unwrap();
    store
        .commit_search_position_batch(&first, &[CachedSearchPositions::default()])
        .unwrap();
    message.id = Uuid::from_u128(1);
    store.insert_message_envelope(&message).unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    db.query_row(
        "INSERT INTO search_message_rows(message_id) VALUES(?1) RETURNING fts_rowid",
        [message.id.to_string()],
        |row| row.get::<_, i64>(0),
    )
    .and_then(|rowid| {
        db.execute(
            "INSERT INTO search_index_legacy(rowid,message_id,body) VALUES(?1,?2,'importedtoken')",
            (rowid, message.id.to_string()),
        )
    })
    .unwrap();
    let end = store.next_search_position_batch(1).unwrap().unwrap();
    assert!(end.messages.is_empty());
    store.commit_search_position_batch(&end, &[]).unwrap();
    let imported = store.next_search_position_batch(1).unwrap().unwrap();
    assert_eq!(imported.messages, [(message.id.to_string(), None)]);
    store
        .commit_search_position_batch(&imported, &[CachedSearchPositions::default()])
        .unwrap();
    let end = store.next_search_position_batch(1).unwrap().unwrap();
    store.commit_search_position_batch(&end, &[]).unwrap();
    assert!(store.next_search_position_batch(1).unwrap().is_none());
    assert_search_ids(&store, "importedtoken", &[message.id]);
}
