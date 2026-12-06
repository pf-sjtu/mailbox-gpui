use super::*;

#[test]
fn round10_exact_phrases_preserve_positions_in_search_count_and_pages() {
    let store = MailboxStore::open(":memory:").expect("隔离数据库");
    let add = |body: &str| {
        let (_, _, message) = seed_message(&store, "Notice", "");
        store
            .index_message_content(message.id, "alice@example.test", "", "Notice", body, "")
            .unwrap();
        message.id
    };
    let single = add("incident retry");
    let double = add("incident retry retry");
    let repeated_status = add("status old incident status pending");
    let adjacent_status = add("incident status pending");
    let non_adjacent = add("incident status old pending");
    let chinese = add("核对项目进度和合同发票");
    add("核对项目最新进度和合同发票");
    let chinese_repeated = add("核对发票发票");
    let chinese_phrase = [(chinese, "项目进度"), (chinese_repeated, "发票发票")];
    for (query, expected) in [
        (r#""retry retry""#, vec![double]),
        (
            r#"incident subject:Notice -"retry retry""#,
            vec![non_adjacent, adjacent_status, repeated_status, single],
        ),
        (
            r#"incident "status pending" -retry subject:Notice"#,
            vec![adjacent_status, repeated_status],
        ),
    ]
    .into_iter()
    .chain(chinese_phrase.map(|(id, phrase)| (phrase, vec![id])))
    {
        let quoted;
        let query = if query.contains('"') {
            query
        } else {
            quoted = format!("\"{query}\"");
            &quoted
        };
        let query = parse_advanced_search_syntax(query);
        let ids = |limit, offset| {
            store
                .search_message_results_advanced(&query, limit, offset)
                .unwrap()
                .into_iter()
                .map(|hit| hit.envelope.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(10, 0), expected, "{query:?}");
        assert_eq!(
            store.count_search_messages(&query).unwrap(),
            expected.len() as u64
        );
        let mut cursor = None;
        for (offset, id) in expected.iter().enumerate() {
            assert_eq!(ids(1, u32::try_from(offset).unwrap()), [*id]);
            let page = store
                .search_message_results_after(&query, 1, cursor.take())
                .unwrap();
            assert_eq!(page.len(), 1);
            assert_eq!(page[0].envelope.id, *id);
            cursor.clone_from(&page[0].cursor);
        }
        assert!(
            store
                .search_message_results_after(&query, 1, cursor)
                .unwrap()
                .is_empty()
        );
    }
}
