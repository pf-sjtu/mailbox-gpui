use super::*;
use mailbox_storage::CachedSearchPositions;

const CACHED_BODY: &str = "status old status pending retry retry 核对发票发票";

#[test]
fn round10_position_repair_resumes_without_losing_legacy_terms() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy.sqlite");
    let store = MailboxStore::open(&path).unwrap();
    let (account, _, mut sample) = seed_message(&store, "Notice", "");
    let cached_id = Uuid::from_u128(1);
    let uncached_id = Uuid::from_u128(2);
    for (id, body) in [
        (cached_id, CACHED_BODY),
        (uncached_id, "retry retry unbackedtoken"),
    ] {
        sample.id = id;
        store.insert_message_envelope(&sample).unwrap();
        store
            .index_message_content(id, "alice@example.test", "", "Notice", body, "")
            .unwrap();
    }
    store
        .set_message_body_ref(cached_id, "messages/old.eml")
        .unwrap();
    drop(store);
    legacy_search::rewrite(&path, 52);
    let query = parse_advanced_search_syntax(r#""retry retry""#);
    let store = MailboxStore::open(&path).unwrap();
    assert!(store.search_positions_incomplete().unwrap());
    assert_eq!(store.count_search_messages(&query).unwrap(), 0);
    assert_search_ids(&store, "unbackedtoken", &[uncached_id]);
    let batch = store.next_search_position_batch(1).unwrap().unwrap();
    assert_eq!(
        batch.messages,
        [(cached_id.to_string(), Some("messages/old.eml".to_owned()))]
    );
    store
        .set_message_body_ref(cached_id, "messages/new.eml")
        .unwrap();
    let body = || CachedSearchPositions {
        body: Some(CACHED_BODY.to_owned()),
        ..Default::default()
    };
    assert_eq!(
        store
            .commit_search_position_batch(&batch, &[body()])
            .unwrap(),
        0
    );
    let batch = store.next_search_position_batch(1).unwrap().unwrap();
    assert_eq!(batch.messages[0].1.as_deref(), Some("messages/new.eml"));
    assert_eq!(
        store
            .commit_search_position_batch(&batch, &[body()])
            .unwrap(),
        1
    );
    assert_eq!(store.count_search_messages(&query).unwrap(), 1);
    drop(store);
    let store = MailboxStore::open(&path).unwrap();
    let batch = store.next_search_position_batch(1).unwrap().unwrap();
    assert_eq!(batch.messages, [(uncached_id.to_string(), None)]);
    assert_eq!(
        store
            .commit_search_position_batch(&batch, &[CachedSearchPositions::default()])
            .unwrap(),
        1
    );
    let end = store.next_search_position_batch(1).unwrap().unwrap();
    assert!(end.messages.is_empty());
    store.commit_search_position_batch(&end, &[]).unwrap();
    assert!(store.next_search_position_batch(1).unwrap().is_none());
    assert!(store.search_positions_incomplete().unwrap());
    assert_search_ids(&store, "unbackedtoken", &[uncached_id]);
    assert_eq!(store.count_search_messages(&query).unwrap(), 1);
    store
        .upsert_search_document_full(account.id, uncached_id, "", "retry retry unbackedtoken", "")
        .unwrap();
    assert!(!store.search_positions_incomplete().unwrap());
    assert_eq!(store.count_search_messages(&query).unwrap(), 2);
}
