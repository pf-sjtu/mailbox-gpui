use super::*;

#[test]
fn search_path_does_not_bulk_reindex_missing() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (_account, _folder, indexed) = seed_message(&store, "已索引", "body");
    let (_account, _folder, missing) = seed_message(&store, "未索引主题发票", "摘要发票");
    store
        .index_message_content(indexed.id, "a@example.com", "", "已索引", "body", "")
        .expect("index");

    // 热路径搜索不得 bulk reindex：之后 reindex 仍应能补到 missing。
    let _ = store
        .search_message_results("已索引", 10, 0)
        .expect("search");
    let healed = store
        .reindex_missing_search_from_envelopes(50)
        .expect("reindex");
    assert_eq!(
        healed, 1,
        "exactly one missing envelope should remain after search"
    );

    let hits = store
        .search_message_results("发票", 10, 0)
        .expect("search after reindex");
    assert!(
        hits.iter().any(|h| h.envelope.id == missing.id),
        "reindexed message should be findable"
    );
}

#[test]
fn advanced_search_filters_by_date_epoch() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, folder, _) = seed_message(&store, "占位", "占位");
    let older = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account.id,
        folder_id: folder.id,
        from: EmailAddress {
            display_name: Some("Alice".to_owned()),
            address: "alice@example.com".to_owned(),
        },
        subject: "旧发票".to_owned(),
        snippet: "旧内容".to_owned(),
        seen: false,
        flagged: false,
        pinned: false,
        has_attachment: false,
        date_epoch: Some(1_600_000_000),
        thread_id: None,
        rfc_message_id: None,
        in_reply_to: None,
        snoozed_until_epoch: None,
        category_bucket: None,
        sub_kind: None,
        extracted_code: None,
        is_vip: false,
    };
    let newer = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account.id,
        folder_id: folder.id,
        from: EmailAddress {
            display_name: Some("Alice".to_owned()),
            address: "alice@example.com".to_owned(),
        },
        subject: "新发票".to_owned(),
        snippet: "新内容".to_owned(),
        seen: false,
        flagged: false,
        pinned: false,
        has_attachment: false,
        date_epoch: Some(1_700_000_000),
        thread_id: None,
        rfc_message_id: None,
        in_reply_to: None,
        snoozed_until_epoch: None,
        category_bucket: None,
        sub_kind: None,
        extracted_code: None,
        is_vip: false,
    };
    store
        .insert_message_envelope(&older)
        .expect("older inserts");
    store
        .insert_message_envelope(&newer)
        .expect("newer inserts");
    for message in [&older, &newer] {
        store
            .index_message_content(
                message.id,
                "alice@example.com",
                "",
                &message.subject,
                &message.snippet,
                "",
            )
            .expect("index");
    }

    let mut query = parse_advanced_search_syntax("发票 after:2022-01-01");
    // after:2022-01-01 ≈ 1640995200；只应命中 newer
    let hits = store
        .search_message_results_advanced(&query, 10, 0)
        .expect("date filter search");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].envelope.id, newer.id);

    query = parse_advanced_search_syntax("发票 before:2022-01-01");
    let hits = store
        .search_message_results_advanced(&query, 10, 0)
        .expect("before filter search");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].envelope.id, older.id);
}

#[test]
fn advanced_search_filters_by_fields_scope_and_sort() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, inbox, invoice) = seed_message(&store, "报销发票", "请审批");
    let archive = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Archive".to_owned(),
        path: "Archive".to_owned(),
        special_use: Some(SpecialUse::Archive),
        subscribed: true,
        parent_id: None,
    };
    store.insert_folder(&archive).expect("archive inserts");
    let archived = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account.id,
        folder_id: archive.id,
        from: EmailAddress {
            display_name: Some("Carol".to_owned()),
            address: "carol@example.com".to_owned(),
        },
        subject: "报销发票归档".to_owned(),
        snippet: "已归档".to_owned(),
        seen: true,
        flagged: false,
        pinned: false,
        has_attachment: true,
        date_epoch: None,
        thread_id: None,
        rfc_message_id: None,
        in_reply_to: None,
        snoozed_until_epoch: None,
        category_bucket: None,
        sub_kind: None,
        extracted_code: None,
        is_vip: false,
    };
    store
        .insert_message_envelope(&archived)
        .expect("archived inserts");
    store
        .index_message_content(
            invoice.id,
            "Alice <alice@example.com>",
            "User <user@example.com>",
            "报销发票",
            "发票请审批",
            "invoice.pdf",
        )
        .expect("invoice indexes");
    store
        .index_message_content(
            archived.id,
            "Carol <carol@example.com>",
            "User <user@example.com>",
            "报销发票归档",
            "发票已经归档",
            "archive.pdf",
        )
        .expect("archived indexes");
    store
        .update_message_flags(invoice.id, Some(false), Some(true))
        .expect("invoice flags update");

    let mut query =
        parse_advanced_search_syntax("from:alice subject:报销 is:unread is:flagged 发票");
    query.account_id = Some(account.id);
    query.folder_id = Some(inbox.id);

    let hits = store
        .search_message_results_advanced(&query, 10, 0)
        .expect("advanced search");

    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].envelope.id, invoice.id);

    let archived_only = AdvancedSearchQuery {
        folder_id: Some(archive.id),
        has_attachment: Some(true),
        sort: SearchSort::CreatedAsc,
        ..AdvancedSearchQuery::default()
    };
    let hits = store
        .search_message_results_advanced(&archived_only, 10, 0)
        .expect("folder scoped search");

    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].envelope.id, archived.id);
}
