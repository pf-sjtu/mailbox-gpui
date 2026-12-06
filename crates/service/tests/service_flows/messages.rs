use super::{account, folder, isolated_profile, message, request};
use mailbox_core::{AppConfig, ImapFolderState, ImapMessageUid, ProtocolKind, SpecialUse};
use mailbox_service::{folder as folders, message as mail};
use mailbox_storage::{BlobStore, MailboxStore};
use serde_json::json;
use uuid::Uuid;

#[test]
fn label_rename_merges_matches_and_keeps_other_accounts_unchanged() {
    let Some(paths) = isolated_profile(
        "messages::label_rename_merges_matches_and_keeps_other_accounts_unchanged",
    ) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "labels@example.test", ProtocolKind::Pop3Smtp);
    let other = account(&store, "other-labels@example.test", ProtocolKind::Pop3Smtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let other_inbox = folder(&store, &other, "INBOX", Some(SpecialUse::Inbox), None);
    let id = message(&store, &inbox, "Tagged", 1);
    let foreign = message(&store, &other_inbox, "Other tagged", 2);
    store
        .replace_message_labels(id, &["project".to_owned(), "team".to_owned()])
        .unwrap();
    store
        .replace_message_labels(foreign, &["project".to_owned()])
        .unwrap();
    let match_label = |label: &str, ids: &[Uuid]| {
        mail::labels::message_label_match(request(
            json!({"account_id": owner.id, "label": label, "message_ids": ids}),
        ))
    };
    assert_eq!(
        match_label("project", &[id, foreign]).unwrap(),
        [id.to_string()]
    );
    assert!(match_label("project", &vec![id; 1001]).is_err());
    let rename = |to: &str| {
        mail::labels::message_label_rename(request(
            json!({"account_id": owner.id, "from": "project", "to": to}),
        ))
    };
    assert!(rename("junk").is_err());
    assert_eq!(rename("team").unwrap(), 1);
    assert_eq!(
        mail::labels::message_label_catalog(owner.id).unwrap(),
        ["team"]
    );
    assert_eq!(store.message_labels(foreign).unwrap(), ["project"]);
    assert_eq!(
        match_label("team", &[id, foreign]).unwrap(),
        [id.to_string()]
    );
}

#[tokio::test]
async fn relevance_cursor_stays_in_scope_and_detects_index_changes() {
    let Some(paths) =
        isolated_profile("messages::relevance_cursor_stays_in_scope_and_detects_index_changes")
    else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "search@example.test", ProtocolKind::ImapSmtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let other = account(&store, "other@example.test", ProtocolKind::ImapSmtp);
    let other_inbox = folder(&store, &other, "INBOX", Some(SpecialUse::Inbox), None);
    let first = message(&store, &inbox, "citrine shipment", 11);
    let second = message(&store, &inbox, "citrine dispatch", 12);
    let unrelated = message(&store, &other_inbox, "citrine distractor", 13);
    for (id, account_id) in [(first, owner.id), (second, owner.id), (unrelated, other.id)] {
        store
            .upsert_search_document_full(account_id, id, "", "", "")
            .unwrap();
    }
    store
        .set_message_created_at(first, "2026-01-01 00:00:00")
        .unwrap();
    store
        .set_message_created_at(second, "2026-01-02 00:00:00")
        .unwrap();

    let search = |query: &str, cursor: Option<String>| {
        mail::search_query(request(json!({
            "query": query, "limit": 1, "offset": 0, "account_id": owner.id,
            "folder_id": inbox.id, "cursor_mode": true, "after": cursor, "sort": "relevance"
        })))
    };
    let first_page = search("citrine", None).await.unwrap();
    assert_eq!(first_page.len(), 1);
    let first_hit = &first_page[0];
    assert!(
        first_hit
            .subject_highlight
            .iter()
            .any(|span| span.highlighted && span.text == "citrine")
    );
    let cursor = first_hit.continuation.clone().unwrap();
    let next = search("citrine", Some(cursor.clone())).await.unwrap();
    assert_eq!(next.len(), 1);
    let mut ids = vec![
        first_hit.message.message_id.clone(),
        next[0].message.message_id.clone(),
    ];
    ids.sort_unstable();
    let mut expected = vec![first.to_string(), second.to_string()];
    expected.sort_unstable();
    assert_eq!(ids, expected);
    let end = search("citrine", next[0].continuation.clone())
        .await
        .unwrap();
    assert!(end.is_empty());
    let error = search("shipment", Some(cursor.clone())).await.unwrap_err();
    assert_eq!(error, "SEARCH_CURSOR_INVALID");

    let new = message(&store, &inbox, "citrine newcomer", 14);
    store
        .set_message_created_at(new, "2026-01-03 00:00:00")
        .unwrap();
    store
        .upsert_search_document_full(owner.id, new, "", "updated body", "")
        .unwrap();
    let error = search("citrine", Some(cursor)).await.unwrap_err();
    assert!(error.contains("SEARCH_RESULTS_CHANGED"), "{error}");
    let offset_page = mail::search_query(request(json!({
        "query": "citrine", "limit": 1, "offset": 1, "account_id": owner.id, "sort": "created_desc"
    })))
    .await
    .unwrap();
    assert_eq!(offset_page[0].message.message_id, second.to_string());
    assert!(offset_page[0].continuation.is_none());
}

#[tokio::test]
async fn default_search_service_orders_receipt_times_across_years() {
    let Some(paths) =
        isolated_profile("messages::default_search_service_orders_receipt_times_across_years")
    else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let account = account(&store, "sorting@example.test", ProtocolKind::Exchange);
    let inbox = folder(&store, &account, "inbox", Some(SpecialUse::Inbox), None);
    let old = message(&store, &inbox, "alpha alpha alpha", 1);
    let new = message(&store, &inbox, "alpha release", 2);
    let middle = message(&store, &inbox, "alpha archive", 3);
    for (id, epoch) in [
        (old, 1_701_648_000),
        (new, 1_784_025_600),
        (middle, 1_708_214_400),
    ] {
        store.update_message_date_epoch(id, epoch).unwrap();
        store
            .upsert_search_document_full(account.id, id, "", "", "")
            .unwrap();
    }
    let search = |after: Option<String>| {
        mail::search_query(request(json!({
            "query": "alpha", "limit": 2, "offset": 0, "cursor_mode": true, "after": after,
        })))
    };
    let head = search(None).await.unwrap();
    let remainder = search(head.last().unwrap().continuation.clone())
        .await
        .unwrap();
    assert_eq!(head[0].total_matches, Some(3));
    assert_eq!(
        head.into_iter()
            .chain(remainder)
            .map(|row| row.message.message_id)
            .collect::<Vec<_>>(),
        [new.to_string(), middle.to_string(), old.to_string()]
    );
}

#[tokio::test]
async fn search_resolves_localized_and_disambiguated_folder_names() {
    let Some(paths) =
        isolated_profile("messages::search_resolves_localized_and_disambiguated_folder_names")
    else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let alpha = account(&store, "alpha@example.test", ProtocolKind::ImapSmtp);
    let beta = account(&store, "beta@example.test", ProtocolKind::ImapSmtp);
    let inbox_a = folder(&store, &alpha, "INBOX", Some(SpecialUse::Inbox), None);
    let inbox_b = folder(&store, &beta, "INBOX", Some(SpecialUse::Inbox), None);
    let projects = folder(&store, &alpha, "Projects", None, None);
    let studio = folder(&store, &alpha, "Studio", None, None);
    let review_a = folder(&store, &alpha, "Review", None, Some(&projects));
    let review_b = folder(&store, &alpha, "Review", None, Some(&studio));
    let quoted = folder(&store, &alpha, r#""Sales" "Ops""#, None, None);
    let quoted_subject = r#"Quarterly "review" C:\组"#;
    let quoted_id = message(&store, &quoted, quoted_subject, 10).to_string();
    message(&store, &quoted, "Unrelated", 11);
    message(&store, &projects, quoted_subject, 12);
    let ids = [&inbox_a, &inbox_b, &review_a, &review_b]
        .into_iter()
        .zip(0_i64..)
        .map(|(folder, date)| message(&store, folder, "Folder fixture", date))
        .map(|id| id.to_string())
        .collect::<Vec<_>>();
    for (query, expected) in [
        ("in:收件箱", vec![&ids[1], &ids[0]]),
        ("in:收件箱 account:beta", vec![&ids[1]]),
        ("in:Review", vec![&ids[3], &ids[2]]),
        (r#"in:"Review · Projects""#, vec![&ids[2]]),
        ("in:DoesNotExist", vec![]),
        (
            r#"in:"""Sales"" ""Ops""" subject:"Quarterly ""review"" C:\\组""#,
            vec![&quoted_id],
        ),
    ] {
        let rows = mail::search_query(request(json!({"query": query, "limit": 10, "offset": 0})))
            .await
            .unwrap();
        assert_eq!(
            rows.iter()
                .map(|row| &row.message.message_id)
                .collect::<Vec<_>>(),
            expected,
            "{query}"
        );
    }
}

#[tokio::test]
async fn search_refresh_rebuilds_the_loaded_prefix_and_continuation_after_changes() {
    let Some(paths) = isolated_profile(
        "messages::search_refresh_rebuilds_the_loaded_prefix_and_continuation_after_changes",
    ) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "refresh@example.test", ProtocolKind::ImapSmtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let mut ordered = Vec::new();
    for date in 1..=325 {
        ordered.push(message(&store, &inbox, "Refresh fixture", date));
    }
    let request_page = |limit: u32, after: Option<String>| {
        request(json!({
            "query": "subject:Refresh",
            "limit": limit, "offset": 0, "cursor_mode": true, "after": after,
        }))
    };
    let first = mail::search_query(request_page(80, None)).await.unwrap();
    let second = mail::search_query(request_page(80, first.last().unwrap().continuation.clone()))
        .await
        .unwrap();
    assert_eq!(second.len(), 80);
    let moved = ordered.pop().unwrap();
    let removed = ordered.pop().unwrap();
    store.update_message_date_epoch(moved, 0).unwrap();
    store.delete_message_with_outbox(removed, &[]).unwrap();
    ordered.reverse();
    ordered.push(moved);
    ordered.insert(0, message(&store, &inbox, "Refresh fixture", 400));
    let refreshed = mailbox_service::message::search_query_window(request_page(260, None))
        .await
        .unwrap();
    assert_eq!(refreshed.len(), 260);
    assert_eq!(refreshed[0].total_matches, Some(325));
    let tail = mail::search_query(request_page(
        80,
        refreshed.last().unwrap().continuation.clone(),
    ))
    .await
    .unwrap();
    assert_eq!(
        refreshed
            .into_iter()
            .chain(tail)
            .map(|row| row.message.message_id)
            .collect::<Vec<_>>(),
        ordered
            .into_iter()
            .map(|id| id.to_string())
            .collect::<Vec<_>>(),
    );
}

#[tokio::test]
async fn search_filters_before_the_first_page_and_binds_the_cursor() {
    let Some(paths) =
        isolated_profile("messages::search_filters_before_the_first_page_and_binds_the_cursor")
    else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "filter@example.test", ProtocolKind::ImapSmtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let matching = message(&store, &inbox, "Filter fixture", 1);
    store
        .update_message_flags(matching, None, Some(true))
        .unwrap();
    store.update_message_has_attachment(matching, true).unwrap();
    store
        .set_message_category_override(matching, Some(mailbox_core::CategoryBucket::Priority))
        .unwrap();
    store
        .snooze_message(matching, Some(4_102_444_800), 1)
        .unwrap();
    for date in 2..=81 {
        let id = message(&store, &inbox, "Filter fixture", date);
        store.update_message_flags(id, Some(true), None).unwrap();
    }
    let page = |query: &str, filters: serde_json::Value, after: Option<String>| {
        mail::search_query(request(json!({
            "query": query, "limit": 80, "offset": 0, "cursor_mode": true, "after": after, "filters": filters,
        })))
    };
    let starred = json!({"quick":"starred"});
    for filters in [
        starred.clone(),
        json!({"quick":"unread"}),
        json!({"quick":"attachment"}),
        json!({"category":"priority"}),
        json!({"snoozed":true}),
    ] {
        let rows = page("subject:Filter", filters, None).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].message.message_id, matching.to_string());
        assert_eq!(rows[0].total_matches, Some(1));
    }
    assert!(
        page("subject:Filter is:unstarred", starred.clone(), None)
            .await
            .unwrap()
            .is_empty()
    );
    let all = page("subject:Filter", json!({}), None).await.unwrap();
    assert_eq!(all.len(), 80);
    let cursor = all.last().unwrap().continuation.clone();
    assert!(
        page("subject:Filter", starred.clone(), cursor.clone())
            .await
            .is_err()
    );
    let tail = page("subject:Filter", json!({}), cursor).await.unwrap();
    assert_eq!(tail[0].message.message_id, matching.to_string());
    let fallback = page("Filter", starred.clone(), None).await.unwrap();
    assert_eq!(fallback[0].message.message_id, matching.to_string());
    assert!(fallback[0].legacy_fallback);
    store
        .upsert_search_document_full(owner.id, matching, "Filter fixture", "", "")
        .unwrap();
    let indexed = page("Filter", starred, None).await.unwrap();
    assert_eq!(indexed[0].message.message_id, matching.to_string());
    assert!(!indexed[0].legacy_fallback);
}

#[tokio::test]
async fn folder_delete_keeps_shared_blob_until_last_copy_and_clears_fts() {
    let Some(paths) = isolated_profile(
        "messages::folder_delete_keeps_shared_blob_until_last_copy_and_clears_fts",
    ) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "blobs@example.test", ProtocolKind::ImapSmtp);
    let create = |name| {
        let created = folders::folder_create(request(json!({
            "account_id": owner.id, "parent_path": "", "name": name,
            "separator": "/", "local_only": true
        })))
        .unwrap();
        assert!(created.queued_sync_operation_id.is_none());
        Uuid::parse_str(&created.folder_id).unwrap()
    };
    let source = create("Local source");
    let destination = create("Local destination");
    let source_folder = store.folder_by_id(source).unwrap();
    let id = message(&store, &source_folder, "shared copy", 20);
    let blobs = BlobStore::open_app_blobs(&paths).unwrap();
    let reference = blobs
        .put_message_body(id, b"From: sender@example.test\r\n\r\nzirconium")
        .unwrap();
    store.set_message_body_ref(id, &reference).unwrap();
    store
        .upsert_search_document_full(owner.id, id, "", "zirconium", "")
        .unwrap();
    let copied = tokio::task::spawn_blocking(move || {
        mail::message_copy(request(json!({
            "message_id": id, "target_folder_id": destination
        })))
        .unwrap()
    })
    .await
    .unwrap();
    assert!(copied.queued_sync_operation_id.is_none());
    let copy_id = Uuid::parse_str(&copied.message_id).unwrap();
    assert_eq!(
        store.message_body_ref(copy_id).unwrap().as_deref(),
        Some(reference.as_str())
    );
    let search = || {
        mail::search_query(request(json!({
            "query": "zirconium", "limit": 10, "offset": 0, "account_id": owner.id
        })))
    };
    assert_eq!(search().await.unwrap().len(), 2);

    let delete = |folder_id: Uuid| {
        let result = folders::folder_delete(request(json!({"folder_id": folder_id}))).unwrap();
        assert!(result.queued_sync_operation_id.is_none());
    };
    delete(source);
    assert!(paths.blob_dir().join(&reference).is_file());
    assert!(store.message_envelope(id).is_err());
    let remaining = search().await.unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].message.message_id, copied.message_id);
    delete(destination);
    assert!(!paths.blob_dir().join(&reference).exists());
    assert!(search().await.unwrap().is_empty());
    assert!(store.list_pending_outbox_operations(20).unwrap().is_empty());
}

#[tokio::test]
async fn readonly_folder_move_and_bulk_delete_preserve_mail_and_pending_intent() {
    let Some(paths) = isolated_profile(
        "messages::readonly_folder_move_and_bulk_delete_preserve_mail_and_pending_intent",
    ) else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "readonly@example.test", ProtocolKind::ImapSmtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let archive = folder(&store, &owner, "Archive", Some(SpecialUse::Archive), None);
    let id = message(&store, &inbox, "remote mail", 30);
    store
        .upsert_imap_folder_state(
            owner.id,
            &ImapFolderState {
                folder_id: inbox.id,
                uid_validity: Some(17),
                uid_next: Some(5),
                highest_modseq: None,
                cursor_json: "{}".to_owned(),
                error_json: None,
            },
        )
        .unwrap();
    store
        .upsert_imap_message_uid(&ImapMessageUid {
            account_id: owner.id,
            folder_id: inbox.id,
            message_id: id,
            uid: 4,
            uid_validity: 17,
        })
        .unwrap();

    let mark = |seen| mail::message_update_flags(request(json!({"message_id": id, "seen": seen})));
    let queued = mark(true).await.unwrap().queued_sync_operation_id.unwrap();
    let pending = store.list_pending_outbox_operations(10).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].id.to_string(), queued);
    assert_eq!(pending[0].kind, mailbox_core::OutboxOperationKind::SetFlags);

    let mut config = AppConfig::default();
    config
        .account_policies
        .insert(owner.email, request(json!({"read_only": true})));
    config.save_to_paths(&paths).unwrap();
    assert!(
        mark(false)
            .await
            .unwrap()
            .queued_sync_operation_id
            .is_none()
    );
    assert!(!store.message_envelope(id).unwrap().seen);
    let batch = tokio::task::spawn_blocking(move || {
        let error = mail::message_move(request(json!({
            "message_id": id, "target_folder_id": archive.id
        })))
        .unwrap_err();
        assert!(error.contains("read-only"), "{error}");
        mail::message_batch(request(json!({
            "message_ids": [id], "action": {"kind": "delete"}
        })))
        .unwrap()
    })
    .await
    .unwrap();
    assert_eq!((batch.success_count, batch.failure_count), (0, 1));
    assert_eq!(batch.failures[0].message_id, id.to_string());
    assert_eq!(store.message_envelope(id).unwrap().folder_id, inbox.id);
    assert_eq!(
        store.list_pending_outbox_operations(10).unwrap()[0].id,
        pending[0].id
    );
}

#[tokio::test]
async fn folder_hierarchy_lists_flat_conversations_and_keyset_pages() {
    let Some(paths) =
        isolated_profile("messages::folder_hierarchy_lists_flat_conversations_and_keyset_pages")
    else {
        return;
    };
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let owner = account(&store, "lists@example.test", ProtocolKind::ImapSmtp);
    let inbox = folder(&store, &owner, "INBOX", Some(SpecialUse::Inbox), None);
    let child = folder(&store, &owner, "Nested", None, Some(&inbox));
    let root_message = message(&store, &inbox, "first at root", 1);
    let nested_message = message(&store, &child, "nested newest", 2);
    let list = |mode: &str, include_descendants| {
        mail::message_list_folder(request(json!({
            "folder_id": inbox.id, "limit": 20, "offset": 0, "mode": mode,
            "include_descendants": include_descendants
        })))
    };
    let flat = list("flat", true).await.unwrap();
    assert_eq!(flat.len(), 2);
    assert!(
        matches!(&flat[0], mailbox_service::dtos::MessageListItemDto::Message(item) if item.message_id == nested_message.to_string())
    );
    assert_eq!(list("flat", false).await.unwrap().len(), 1);
    let conversations = list("conversation", false).await.unwrap();
    let mailbox_service::dtos::MessageListItemDto::Thread(thread) = &conversations[0] else {
        panic!("会话模式应返回会话摘要");
    };
    let members = mail::message_list_thread(request(json!({
        "thread_id": thread.thread_id, "limit": 20, "offset": 0
    })))
    .await
    .unwrap();
    assert_eq!(members[0].message_id, root_message.to_string());
    assert!(
        list("garbage", true)
            .await
            .unwrap_err()
            .contains("unknown message list mode")
    );

    let page = |after: Option<String>| {
        mail::message_list_page(request(json!({
            "folder_id": inbox.id, "limit": 1, "after": after
        })))
    };
    let first = page(None).await.unwrap();
    assert!(first.has_more);
    assert_eq!(first.items[0].message_id, nested_message.to_string());
    let second = page(first.last_cursor).await.unwrap();
    assert!(!second.has_more);
    assert_eq!(second.items[0].message_id, root_message.to_string());

    let unified = mail::message_list_unified_inbox(request(json!({
        "limit": 10, "offset": 0
    })))
    .await
    .unwrap();
    assert_eq!(unified.len(), 1);
    assert_eq!(unified[0].message_id, root_message.to_string());
}
