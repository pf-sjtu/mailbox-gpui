use super::{AppConfig, MailboxStore, Uuid, execute_message_copy};
use mailbox_core::{AccountPolicy, Folder, FolderLocalMeta};
use mailbox_storage::{AdvancedSearchQuery, SearchHitField};
use serde::Deserialize;
use std::{collections::HashMap, fs, path::PathBuf};

#[derive(Deserialize)]
struct CopySearchFixture {
    source: Uuid,
    body_term: String,
    recipient_term: String,
    attachment_term: Option<String>,
}

fn assert_indexed(
    store: &MailboxStore,
    scope: &AdvancedSearchQuery,
    fixture: &CopySearchFixture,
    expected_id: Uuid,
) {
    let mut searches = vec![
        (
            AdvancedSearchQuery {
                text: fixture.body_term.clone(),
                ..scope.clone()
            },
            Some(SearchHitField::Body),
        ),
        (
            AdvancedSearchQuery {
                to: Some(fixture.recipient_term.clone()),
                ..scope.clone()
            },
            None,
        ),
    ];
    if let Some(term) = &fixture.attachment_term {
        searches.push((
            AdvancedSearchQuery {
                filename: Some(term.clone()),
                ..scope.clone()
            },
            None,
        ));
    }
    for (query, field) in searches {
        let mut offset = 0;
        loop {
            let results = store
                .search_message_results_advanced(&query, 100, offset)
                .expect("scoped search works");
            if results.iter().any(|row| {
                row.envelope.id == expected_id
                    && row.cursor.is_some()
                    && field.is_none_or(|field| row.hit_fields.contains(&field))
            }) {
                break;
            }
            assert_eq!(results.len(), 100, "missing expected {field:?} hit");
            offset += 100;
        }
    }
}

#[test]
#[ignore = "由 scripts/check_local_copy_search.py 准备真实库隔离副本"]
fn local_copy_search_survives_reopen_on_real_snapshot() {
    let work =
        PathBuf::from(std::env::var_os("MAILBOX_COPY_SEARCH_FIXTURE").expect("fixture directory"))
            .canonicalize()
            .expect("canonical fixture directory");
    assert!(
        work.file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("mailbox-copy-search-"))
    );
    let db = work.join("mailbox.sqlite");
    assert!(db.is_file() && !db.is_symlink());
    let fixture: CopySearchFixture = serde_json::from_slice(
        &fs::read(work.join("copy-search-input.json")).expect("fixture input"),
    )
    .unwrap_or_else(|_| panic!("fixture input is invalid"));
    let policies = fs::read(work.join("account-policies.json")).expect("fixture account policies");
    let config = AppConfig {
        account_policies: serde_json::from_slice::<HashMap<String, AccountPolicy>>(&policies)
            .unwrap_or_else(|_| panic!("fixture account policies are invalid")),
        ..AppConfig::default()
    };
    let store = MailboxStore::open(&db).expect("isolated database opens");
    let source = store
        .message_envelope(fixture.source)
        .expect("source query");
    let original_scope = AdvancedSearchQuery {
        account_id: Some(source.account_id),
        folder_id: Some(source.folder_id),
        ..AdvancedSearchQuery::default()
    };
    assert_indexed(&store, &original_scope, &fixture, source.id);

    let target = Folder {
        id: Uuid::new_v4(),
        account_id: source.account_id,
        name: "Local copy search acceptance".to_owned(),
        path: format!("local-copy-search-{}", Uuid::new_v4()),
        special_use: None,
        subscribed: false,
        parent_id: None,
    };
    store
        .insert_folder(&target)
        .expect("local target folder inserts");
    store
        .upsert_folder_local_meta(&FolderLocalMeta {
            folder_id: target.id,
            local_only: true,
            ..FolderLocalMeta::default()
        })
        .expect("target stays local");
    let copy = execute_message_copy(&store, &config, source.id, target.id)
        .unwrap_or_else(|_| panic!("production local copy fails"));
    assert!(copy.queued_sync_operation_id.is_none());
    let copied_id = Uuid::parse_str(&copy.message_id).expect("copied id");
    assert_ne!(copied_id, source.id);
    drop(store);

    let store = MailboxStore::open(&db).expect("isolated database reopens");
    let unchanged = store.message_envelope(source.id).expect("source query");
    assert!(unchanged == source, "source envelope changed");
    assert_indexed(
        &store,
        &AdvancedSearchQuery {
            folder_id: Some(target.id),
            ..original_scope
        },
        &fixture,
        copied_id,
    );
    fs::write(work.join("receipt-id.txt"), copied_id.to_string()).expect("local receipt id");
}
