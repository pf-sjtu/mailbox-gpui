//! 邮件列表分页测试。

use mailbox_core::{Account, AccountStatus, AuthType, EmailAddress, Folder, MessageEnvelope};
use mailbox_core::{CategoryBucket, ProtocolKind, SpecialUse};
use mailbox_storage::MailboxStore;
use uuid::Uuid;

#[test]
fn lists_message_ids_by_folder_without_loading_body() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, folder) = seed_account_and_folder(&store);
    let messages = (0..3)
        .map(|index| message(account.id, folder.id, &format!("subject {index}")))
        .collect::<Vec<_>>();

    store
        .insert_message_envelopes(&messages)
        .expect("messages insert");

    let first_page = store
        .list_message_ids_by_folder(folder.id, 2, 0)
        .expect("first page lists");
    let second_page = store
        .list_message_ids_by_folder(folder.id, 2, 2)
        .expect("second page lists");

    assert_eq!(first_page, vec![messages[2].id, messages[1].id]);
    assert_eq!(second_page, vec![messages[0].id]);
}

#[test]
fn lists_unified_inbox_envelopes_across_accounts() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account_a, inbox_a) = seed_account_and_folder(&store);
    let (account_b, inbox_b) = seed_account_and_folder(&store);
    let archive = Folder {
        id: Uuid::new_v4(),
        account_id: account_b.id,
        name: "Archive".to_owned(),
        path: "Archive".to_owned(),
        special_use: Some(SpecialUse::Archive),
        subscribed: true,
        parent_id: None,
    };
    store.insert_folder(&archive).expect("archive inserts");
    let oldest = message(account_a.id, inbox_a.id, "oldest inbox");
    let newest = message(account_b.id, inbox_b.id, "newest inbox");
    let archived = message(account_b.id, archive.id, "not unified inbox");

    store
        .insert_message_envelope(&oldest)
        .expect("oldest inserts");
    store
        .insert_message_envelope(&archived)
        .expect("archived inserts");
    store
        .insert_message_envelope(&newest)
        .expect("newest inserts");

    let first_page = store
        .list_unified_inbox_envelopes(1, 0)
        .expect("first page lists");
    let second_page = store
        .list_unified_inbox_envelopes(2, 1)
        .expect("second page lists");

    assert_eq!(first_page, vec![newest.clone()]);
    assert_eq!(second_page, vec![oldest]);
}

fn seed_account_and_folder(store: &MailboxStore) -> (Account, Folder) {
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let folder = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Inbox".to_owned(),
        path: "INBOX".to_owned(),
        special_use: Some(SpecialUse::Inbox),
        subscribed: true,
        parent_id: None,
    };
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&folder).expect("folder inserts");
    (account, folder)
}

fn message(account_id: Uuid, folder_id: Uuid, subject: &str) -> MessageEnvelope {
    MessageEnvelope {
        id: Uuid::new_v4(),
        account_id,
        folder_id,
        from: EmailAddress {
            display_name: Some("Alice".to_owned()),
            address: "alice@example.com".to_owned(),
        },
        subject: subject.to_owned(),
        snippet: "snippet".to_owned(),
        seen: false,
        flagged: false,
        pinned: false,
        has_attachment: false,
        date_epoch: None,
        thread_id: None,
        rfc_message_id: None,
        in_reply_to: None,
        snoozed_until_epoch: None,
        category_bucket: None,
        sub_kind: None,
        extracted_code: None,
        is_vip: false,
    }
}

fn message_with_date(
    account_id: Uuid,
    folder_id: Uuid,
    subject: &str,
    date_epoch: i64,
) -> MessageEnvelope {
    let mut env = message(account_id, folder_id, subject);
    env.date_epoch = Some(date_epoch);
    env
}

#[test]
fn lists_envelopes_across_parent_and_descendant_folders_by_date() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, parent) = seed_account_and_folder(&store);
    let child = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Projects".to_owned(),
        path: "INBOX.Projects".to_owned(),
        special_use: None,
        subscribed: true,
        parent_id: Some(parent.id),
    };
    let grandchild = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "2024".to_owned(),
        path: "INBOX.Projects.2024".to_owned(),
        special_use: None,
        subscribed: true,
        parent_id: Some(child.id),
    };
    store.insert_folder(&child).expect("child inserts");
    store
        .insert_folder(&grandchild)
        .expect("grandchild inserts");

    let m_parent = message_with_date(account.id, parent.id, "in parent", 100);
    let m_child = message_with_date(account.id, child.id, "in child", 300);
    let m_grand = message_with_date(account.id, grandchild.id, "in grand", 200);
    store
        .insert_message_envelopes(&[m_parent.clone(), m_child.clone(), m_grand.clone()])
        .expect("messages insert");

    let ids = store
        .folder_ids_with_descendants(parent.id)
        .expect("descendants");
    assert_eq!(ids.len(), 3);

    let listed = store
        .list_message_envelopes_by_folders(&ids, 10, 0)
        .expect("multi folder list");
    let subjects: Vec<_> = listed.iter().map(|m| m.subject.as_str()).collect();
    // date_epoch 降序: child(300), grand(200), parent(100)
    assert_eq!(subjects, vec!["in child", "in grand", "in parent"]);
}

#[test]
fn cursor_pages_stay_contiguous_when_new_mail_precedes_anchor() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (first, inbox_a) = seed_account_and_folder(&store);
    let (second, inbox_b) = seed_account_and_folder(&store);
    let same_a = message_with_date(first.id, inbox_a.id, "same date A", 100);
    let same_b = message_with_date(second.id, inbox_b.id, "same date B", 100);
    let later = message_with_date(second.id, inbox_b.id, "later", 200);
    let mut pinned = message_with_date(first.id, inbox_a.id, "older pinned", 10);
    pinned.pinned = true;
    for mail in [&same_a, &same_b, &later, &pinned] {
        store.insert_message_envelope(mail).expect("insert mail");
    }

    let first_page = store
        .list_mail_page(None, None, 0, None, None, 2)
        .expect("first");
    assert_eq!(
        first_page
            .iter()
            .map(|(_, mail)| mail.id)
            .collect::<Vec<_>>(),
        [pinned.id, later.id]
    );
    let boundary = first_page.last().map(|(key, _)| *key);
    let incoming = message_with_date(first.id, inbox_a.id, "incoming", 300);
    store
        .insert_message_envelope(&incoming)
        .expect("insert incoming");

    let next = store
        .list_mail_page(None, None, 0, boundary, None, 2)
        .expect("next");
    assert_eq!(
        next.iter().map(|(_, mail)| mail.id).collect::<Vec<_>>(),
        [same_b.id, same_a.id]
    );
    let refreshed = store
        .list_mail_page(None, None, 0, None, boundary, 10)
        .expect("refresh");
    assert_eq!(
        refreshed
            .iter()
            .map(|(_, mail)| mail.id)
            .collect::<Vec<_>>(),
        [pinned.id, incoming.id, later.id]
    );
    let inbox_scope = store
        .inbox_folder_ids_for_accounts(&[first.id, first.id])
        .expect("affected account Inbox lookup");
    assert_eq!(inbox_scope, [inbox_a.id]);
    let scoped = store
        .list_mail_page(Some(&inbox_scope), None, 0, None, boundary, 10)
        .expect("scoped refresh");
    assert_eq!(
        scoped.iter().map(|(_, mail)| mail.id).collect::<Vec<_>>(),
        [pinned.id, incoming.id]
    );
}

#[test]
fn unified_first_page_matches_scoped_cursor_and_offset_with_snooze_and_categories() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (first, inbox_a) = seed_account_and_folder(&store);
    let (second, inbox_b) = seed_account_and_folder(&store);
    let now = 1_700_000_000;
    let mut pinned = message_with_date(first.id, inbox_a.id, "older pinned", now - 200);
    pinned.pinned = true;
    let visible = message_with_date(second.id, inbox_b.id, "action", now - 100);
    let snoozed = message_with_date(second.id, inbox_b.id, "snoozed", now - 50);
    for mail in [&pinned, &visible, &snoozed] {
        store.insert_message_envelope(mail).unwrap();
    }
    store
        .set_message_category_override(visible.id, Some(CategoryBucket::Action))
        .unwrap();
    store
        .set_message_category_override(snoozed.id, Some(CategoryBucket::Action))
        .unwrap();
    store
        .snooze_message(snoozed.id, Some(now + 300), now)
        .unwrap();

    let scope = [inbox_a.id, inbox_b.id];
    for (category, expected) in [
        (None, vec![pinned.id, visible.id]),
        (Some(" ACTION "), vec![visible.id]),
        (Some("snoozed"), vec![snoozed.id]),
        (Some("newsletter"), vec![]),
    ] {
        let global = store
            .list_mail_page(None, category, now, None, None, 2)
            .unwrap();
        let scoped = store
            .list_mail_page(Some(&scope), category, now, None, None, 2)
            .unwrap();
        assert_eq!(global, scoped);
        let envelopes = global
            .into_iter()
            .map(|(_, envelope)| envelope)
            .collect::<Vec<_>>();
        assert_eq!(
            envelopes.iter().map(|mail| mail.id).collect::<Vec<_>>(),
            expected
        );
        assert_eq!(
            envelopes,
            store
                .list_unified_inbox_envelopes_filtered(2, 0, category, now)
                .unwrap()
        );
    }
    assert!(
        store
            .list_mail_page(None, None, now, None, None, 0)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn overview_counts_only_inbox_and_keeps_separate_time_windows() {
    const END: i64 = 1_700_000_000;
    const DAY: i64 = 86_400;
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, inbox) = seed_account_and_folder(&store);
    let archive = Folder {
        id: Uuid::new_v4(),
        name: "Archive".to_owned(),
        path: "Archive".to_owned(),
        special_use: Some(SpecialUse::Archive),
        ..inbox.clone()
    };
    store.insert_folder(&archive).expect("archive inserts");
    let mut recent = message_with_date(account.id, inbox.id, "Recent", END - DAY);
    recent.seen = true;
    let older = message_with_date(account.id, inbox.id, "Older", END - 14 * DAY);
    let historical = message_with_date(account.id, inbox.id, "Historical", END - 35 * DAY);
    let archived = message_with_date(account.id, archive.id, "Archived", END - DAY);
    store
        .insert_message_envelopes(&[recent, older, historical, archived])
        .expect("messages insert");

    let overview = store.mail_stats_overview_inbox(END).expect("overview");
    assert_eq!(overview.total_inbox, 3);
    assert_eq!(overview.unread_inbox, 2);
    assert_eq!(overview.last_7d, 1);
    assert_eq!(overview.last_30d, 2);
    assert_eq!(overview.active_days_30d, 2);
}

#[test]
fn default_search_orders_by_receipt_even_when_older_mail_is_more_relevant() {
    let store = MailboxStore::open(":memory:").unwrap();
    let (account, inbox) = seed_account_and_folder(&store);
    let old = message_with_date(account.id, inbox.id, "alpha alpha alpha alpha", 100);
    let recent = message_with_date(account.id, inbox.id, "alpha", 200);
    for message in [&old, &recent] {
        store.insert_message_envelope(message).unwrap();
    }
    store
        .index_message_content(old.id, "alpha", "alpha", "alpha", "alpha", "alpha")
        .unwrap();
    store
        .index_message_content(recent.id, "", "", "alpha", "", "")
        .unwrap();
    let mut query = mailbox_storage::parse_advanced_search_syntax("alpha");
    let head = store.search_message_results_after(&query, 1, None).unwrap();
    assert_eq!(head[0].envelope.id, recent.id);
    let rest = store
        .search_message_results_after(&query, 1, head[0].cursor.clone())
        .unwrap();
    assert_eq!(rest[0].envelope.id, old.id);
    query.sort = mailbox_storage::SearchSort::Relevance;
    let ranked = store.search_message_results_after(&query, 1, None).unwrap();
    assert_eq!(ranked[0].envelope.id, old.id);
}

#[test]
fn search_continuation_preserves_sort_and_ties() {
    use mailbox_storage::{AdvancedSearchQuery, SearchSort};

    let store = MailboxStore::open(":memory:").expect("storage opens");
    let (account, inbox) = seed_account_and_folder(&store);
    let old = message_with_date(account.id, inbox.id, "发票", 100);
    let tied = message_with_date(account.id, inbox.id, "发票", 100);
    let newest = message_with_date(account.id, inbox.id, "发票", 200);
    for message in [&old, &tied, &newest] {
        store
            .insert_message_envelope(message)
            .expect("mail inserted");
        store
            .index_message_content(message.id, "a@example.test", "", "发票", "", "")
            .expect("mail indexed");
    }
    for (sort, expected) in [
        (SearchSort::Relevance, [newest.id, tied.id, old.id]),
        (SearchSort::CreatedDesc, [newest.id, tied.id, old.id]),
        (SearchSort::CreatedAsc, [old.id, tied.id, newest.id]),
    ] {
        let query = AdvancedSearchQuery {
            text: "发票".into(),
            sort,
            ..Default::default()
        };
        let head = store
            .search_message_results_after(&query, 1, None)
            .expect("first page");
        let rest = store
            .search_message_results_after(&query, 2, head[0].cursor.clone())
            .expect("next page");
        assert_eq!(
            head.into_iter()
                .chain(rest)
                .map(|row| row.envelope.id)
                .collect::<Vec<_>>(),
            expected
        );
    }

    let by_date = AdvancedSearchQuery {
        account_id: Some(account.id),
        sort: SearchSort::CreatedDesc,
        ..Default::default()
    };
    let head = store
        .search_message_results_after(&by_date, 1, None)
        .expect("first page");
    let inserted = message_with_date(account.id, inbox.id, "收据", 300);
    store
        .insert_message_envelope(&inserted)
        .expect("new mail inserted");
    let rest = store
        .search_message_results_after(&by_date, 2, head[0].cursor.clone())
        .expect("next page");
    assert_eq!(
        rest.into_iter()
            .map(|row| row.envelope.id)
            .collect::<Vec<_>>(),
        [tied.id, old.id]
    );
}

#[test]
fn advanced_scope_resolves_account_name_and_folder_name_together() {
    let store = MailboxStore::open(":memory:").unwrap();
    let (account, mut first_folder) = seed_account_and_folder(&store);
    first_folder.name = "Quarterly Reports".into();
    store.upsert_folder(&first_folder).unwrap();
    let mut other = account.clone();
    other.id = Uuid::new_v4();
    other.email = "reports@second.invalid".into();
    other.display_name = "Second Office".into();
    store.insert_account(&other).unwrap();
    let mut second_folder = first_folder.clone();
    second_folder.id = Uuid::new_v4();
    second_folder.account_id = other.id;
    store.insert_folder(&second_folder).unwrap();
    let expected = message_with_date(other.id, second_folder.id, "alpha", 100);
    let excluded = message_with_date(account.id, first_folder.id, "alpha", 200);
    for row in [&expected, &excluded] {
        store.insert_message_envelope(row).unwrap();
        store
            .index_message_content(row.id, "test", "", "alpha", "", "")
            .unwrap();
    }
    let query = mailbox_storage::parse_advanced_search_syntax(
        r#"IN:"Quarterly Reports" ACCOUNT:"Second Office" alpha"#,
    );
    let rows = store
        .search_message_results_after(&query, 10, None)
        .unwrap();
    assert_eq!(
        rows.iter().map(|row| row.envelope.id).collect::<Vec<_>>(),
        [expected.id]
    );
    assert_eq!(store.count_search_messages(&query).unwrap(), 1);
}

#[test]
fn alternate_sort_uses_the_same_keys_on_every_page() {
    use mailbox_storage::{AdvancedSearchQuery, SearchSort};
    let store = MailboxStore::open(":memory:").unwrap();
    let (account, inbox) = seed_account_and_folder(&store);
    let mut beta = message_with_date(account.id, inbox.id, "beta", 100);
    beta.from.display_name = Some("Yara".into());
    let mut alpha = message_with_date(account.id, inbox.id, "Alpha", 200);
    alpha.from.display_name = Some("Zoe".into());
    let mut tied = message_with_date(account.id, inbox.id, "alpha", 300);
    tied.from.display_name = Some("Abel".into());
    for message in [&beta, &alpha, &tied] {
        store.insert_message_envelope(message).unwrap();
    }
    for (sort, expected) in [
        (SearchSort::CreatedAsc, [beta.id, alpha.id, tied.id]),
        (SearchSort::Sender, [tied.id, beta.id, alpha.id]),
        (SearchSort::Subject, [tied.id, alpha.id, beta.id]),
    ] {
        let first = store
            .list_sorted_mail_page(Some(&[inbox.id]), None, 0, sort, (None, None), 1)
            .unwrap();
        let (cursor, envelope) = first.into_iter().next().unwrap();
        let rest = store
            .list_sorted_mail_page(Some(&[inbox.id]), None, 0, sort, (Some(cursor), None), 2)
            .unwrap();
        assert_eq!(
            std::iter::once(envelope.id)
                .chain(rest.into_iter().map(|(_, row)| row.id))
                .collect::<Vec<_>>(),
            expected,
        );
        let search = AdvancedSearchQuery {
            folder_id: Some(inbox.id),
            sort,
            ..Default::default()
        };
        let first = store
            .search_message_results_after(&search, 1, None)
            .unwrap();
        let rest = store
            .search_message_results_after(&search, 2, first[0].cursor.clone())
            .unwrap();
        assert_eq!(
            first
                .into_iter()
                .chain(rest)
                .map(|row| row.envelope.id)
                .collect::<Vec<_>>(),
            expected,
        );
    }
}

#[test]
fn search_keeps_the_rest_of_the_query_when_a_date_is_invalid() {
    use mailbox_storage::{SearchDiagnostic, parse_advanced_search_syntax};
    let query = parse_advanced_search_syntax(
        r#"FROM:Alice -From:newsletter TO:"Research Team" SuBjEcT:"Quarterly Report" filename:budget.pdf HAS:no-attachment IS:UNREAD Is:STARRED after:2024-13-40 Q4 unknown:value"#,
    );
    assert_eq!(query.text, "Q4");
    assert_eq!(query.from.as_deref(), Some("Alice"));
    assert_eq!(query.exclude_from.as_deref(), Some("newsletter"));
    assert_eq!(query.to.as_deref(), Some("Research Team"));
    assert_eq!(query.subject.as_deref(), Some("Quarterly Report"));
    assert_eq!(query.filename.as_deref(), Some("budget.pdf"));
    assert_eq!(query.has_attachment, Some(false));
    assert_eq!(query.unread, Some(true));
    assert_eq!(query.flagged, Some(true));
    assert_eq!(query.date_after_epoch, None);
    assert_eq!(
        query.diagnostics,
        [
            SearchDiagnostic::InvalidDate("after".into()),
            SearchDiagnostic::UnknownOperator("unknown".into())
        ]
    );
}

#[test]
fn search_or_only_relaxes_adjacent_words_and_phrases_remain_contiguous() {
    let store = MailboxStore::open(":memory:").unwrap();
    let (account, inbox) = seed_account_and_folder(&store);
    let exact = message_with_date(account.id, inbox.id, "alpha beta delta release notes", 100);
    let alternative =
        message_with_date(account.id, inbox.id, "alpha gamma delta release notes", 200);
    let out_of_order = message_with_date(
        account.id,
        inbox.id,
        "alpha gamma delta release daily notes",
        300,
    );
    let missing_outer = message_with_date(account.id, inbox.id, "alpha beta release notes", 400);
    for row in [&exact, &alternative, &out_of_order, &missing_outer] {
        store.insert_message_envelope(row).unwrap();
        store
            .index_message_content(row.id, "", "", &row.subject, "", "")
            .unwrap();
    }
    let query = mailbox_storage::parse_advanced_search_syntax(
        r#"alpha beta OR gamma delta "release notes""#,
    );
    let rows = store
        .search_message_results_after(&query, 10, None)
        .unwrap();
    assert_eq!(
        rows.iter().map(|row| row.envelope.id).collect::<Vec<_>>(),
        [alternative.id, exact.id]
    );
}

#[test]
fn discovered_dot_hierarchy_preserves_local_folder_identity() {
    let store = MailboxStore::open(":memory:").unwrap();
    let (account, inbox) = seed_account_and_folder(&store);
    let mut parent = inbox.clone();
    parent.id = Uuid::new_v4();
    parent.path = "Projects".into();
    parent.name = "Projects".into();
    parent.special_use = None;
    store.insert_folder(&parent).unwrap();
    let mut discovered = parent.clone();
    discovered.id = Uuid::new_v4();
    let mut child = parent.clone();
    child.id = Uuid::new_v4();
    child.name = "Archive".into();
    child.path = "Projects.Archive".into();
    child.parent_id = Some(discovered.id);
    store
        .persist_imap_folder_roles(account.id, &[child.clone(), discovered])
        .unwrap();
    assert_eq!(
        store.folder_by_id(child.id).unwrap().parent_id,
        Some(parent.id)
    );
}

#[test]
fn legacy_search_pages_all_matches_using_the_original_order() {
    let store = MailboxStore::open(":memory:").unwrap();
    let (account, inbox) = seed_account_and_folder(&store);
    let mut expected = Vec::new();
    for index in 0..43 {
        let message = message_with_date(account.id, inbox.id, "legacyindex", index / 2);
        store.insert_message_envelope(&message).unwrap();
        expected.push(message.id);
    }
    expected.reverse();
    let query = mailbox_storage::parse_advanced_search_syntax("legacyindex");
    let first = store
        .search_message_results_after(&query, 21, None)
        .unwrap();
    assert_eq!(first.len(), 21);
    assert_eq!(store.count_search_messages(&query).unwrap(), 43);
    let second = store
        .search_message_results_after(&query, 21, first.last().unwrap().cursor.clone())
        .unwrap();
    let third = store
        .search_message_results_after(&query, 21, second.last().unwrap().cursor.clone())
        .unwrap();
    assert_eq!(
        first
            .into_iter()
            .chain(second)
            .chain(third)
            .map(|row| row.envelope.id)
            .collect::<Vec<_>>(),
        expected
    );
}

#[test]
fn search_or_binds_to_the_adjacent_phrase_and_excludes_only_exact_phrases() {
    let store = MailboxStore::open(":memory:").unwrap();
    let (account, inbox) = seed_account_and_folder(&store);
    let plain = message_with_date(account.id, inbox.id, "alpha beta", 100);
    let phrase = message_with_date(
        account.id,
        inbox.id,
        "release notes beta old unread draft",
        200,
    );
    let excluded = message_with_date(account.id, inbox.id, "alpha beta old draft", 300);
    let missing = message_with_date(account.id, inbox.id, "release notes", 400);
    for row in [&plain, &phrase, &excluded, &missing] {
        store.insert_message_envelope(row).unwrap();
        store
            .index_message_content(row.id, "", "", &row.subject, "", "")
            .unwrap();
    }
    let query = mailbox_storage::parse_advanced_search_syntax(
        r#"alpha OR "release notes" beta -"old draft""#,
    );
    let rows = store
        .search_message_results_after(&query, 10, None)
        .unwrap();
    assert_eq!(
        rows.iter().map(|row| row.envelope.id).collect::<Vec<_>>(),
        [phrase.id, plain.id]
    );
}
