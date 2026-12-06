use super::*;

#[tokio::test]
async fn legacy_jmap_existing_rows_gain_headers_on_full_and_delta_refresh() {
    for delta in [false, true] {
        let store = MailboxStore::open(":memory:").unwrap();
        let account = seed_account(&store);
        let mb = mailbox("inbox", "Inbox", Some("inbox"));
        let folder = jmap_mailbox_to_folder(account, &mb);
        store.upsert_folder(&folder).unwrap();
        let old = FakeJmapSource {
            email_state: "old".into(),
            emails: vec![email("child", "inbox", &[])],
            pages: StdMutex::new(vec![vec!["child".into()]]),
            ..Default::default()
        };
        sync_jmap_folder_emails(
            &store,
            &old,
            &JmapFolderSyncRequest {
                account_id: account,
                mailbox: &mb,
                query_limit: 100,
            },
        )
        .await
        .unwrap();
        let payload = serde_json::json!({"methodResponses":[["Email/get",{"list":[
            {"id":"child","mailboxIds":{"inbox":true},"subject":"Different child","messageId":["child@example.test"],"references":["late@example.test"]},
            {"id":"parent","mailboxIds":{"inbox":true},"subject":"Different parent","messageId":["late@example.test"]}
        ]},"email-get"]]});
        let fresh = FakeJmapSource {
            email_state: "new".into(),
            emails: mailbox_backends::jmap::parse_email_get_response(&payload).unwrap(),
            pages: StdMutex::new(vec![vec!["child".into(), "parent".into()]]),
            changes: Some(JmapChanges {
                new_state: "new".into(),
                has_more_changes: false,
                created: vec!["parent".into()],
                updated: vec!["child".into()],
                destroyed: Vec::new(),
                cannot_calculate_changes: false,
            }),
            ..Default::default()
        };
        if delta {
            let report = sync_jmap_email_changes(&store, &fresh, account)
                .await
                .unwrap();
            assert_eq!((report.created, report.updated), (1, 1));
        } else {
            let report = sync_jmap_folder_emails(
                &store,
                &fresh,
                &JmapFolderSyncRequest {
                    account_id: account,
                    mailbox: &mb,
                    query_limit: 100,
                },
            )
            .await
            .unwrap();
            assert_eq!((report.inserted, report.skipped_existing), (1, 1));
        }
        let threads = store
            .list_thread_summaries_by_folder(folder.id, 10, 0)
            .unwrap();
        assert_eq!(threads.len(), 1, "legacy refresh delta={delta}");
        assert_eq!(threads[0].message_count, 2);
    }
}

#[tokio::test]
async fn incremental_jmap_created_rows_preserve_references_only_parent() {
    let store = MailboxStore::open(":memory:").unwrap();
    let account = seed_account(&store);
    let folder = jmap_mailbox_to_folder(account, &mailbox("inbox", "Inbox", Some("inbox")));
    store.upsert_folder(&folder).unwrap();
    store
        .upsert_jmap_account_state(&JmapAccountState {
            account_id: account,
            mailbox_state: None,
            email_state: Some("before".into()),
            error_json: None,
        })
        .unwrap();
    let payload = serde_json::json!({"methodResponses":[["Email/get",{"list":[
        {"id":"child","mailboxIds":{"inbox":true},"subject":"Different child","messageId":["child@example.test"],"references":["late@example.test"]},
        {"id":"parent","mailboxIds":{"inbox":true},"subject":"Different parent","messageId":["late@example.test"]}
    ]},"email-get"]]});
    let source = FakeJmapSource {
        emails: mailbox_backends::jmap::parse_email_get_response(&payload).unwrap(),
        changes: Some(JmapChanges {
            new_state: "after".into(),
            has_more_changes: false,
            created: vec!["child".into(), "parent".into()],
            updated: Vec::new(),
            destroyed: Vec::new(),
            cannot_calculate_changes: false,
        }),
        ..Default::default()
    };
    let report = sync_jmap_email_changes(&store, &source, account)
        .await
        .unwrap();
    assert_eq!(report.created, 2);
    let threads = store
        .list_thread_summaries_by_folder(folder.id, 10, 0)
        .unwrap();
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].message_count, 2);
    assert_eq!(
        store
            .jmap_account_state(account)
            .unwrap()
            .unwrap()
            .email_state
            .as_deref(),
        Some("after")
    );
}
#[tokio::test]
async fn legacy_jmap_sync_preserves_references_only_late_parent() {
    let store = MailboxStore::open(":memory:").unwrap();
    let account = seed_account(&store);
    let mb = mailbox("inbox", "Inbox", Some("inbox"));
    store
        .upsert_folder(&jmap_mailbox_to_folder(account, &mb))
        .unwrap();
    let payload = serde_json::json!({"methodResponses":[["Email/get",{"list":[
        {"id":"child","mailboxIds":{"inbox":true},"subject":"Different child","messageId":["child@example.test"],"references":["late@example.test"]},
        {"id":"parent","mailboxIds":{"inbox":true},"subject":"Different parent","messageId":["late@example.test"]}
    ]},"email-get"]]});
    let emails = mailbox_backends::jmap::parse_email_get_response(&payload).unwrap();
    let source = FakeJmapSource {
        emails,
        pages: StdMutex::new(vec![vec!["child".into(), "parent".into()]]),
        ..Default::default()
    };
    sync_jmap_folder_emails(
        &store,
        &source,
        &JmapFolderSyncRequest {
            account_id: account,
            mailbox: &mb,
            query_limit: 100,
        },
    )
    .await
    .unwrap();
    let threads = store
        .list_thread_summaries_by_folder(jmap_folder_id(account, "inbox"), 10, 0)
        .unwrap();
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].message_count, 2);
}

#[tokio::test]
async fn account_jmap_sync_preserves_references_only_late_parent() {
    let dir = tempfile::tempdir().unwrap();
    let db =
        mailbox_storage::DbService::open_app(&mailbox_core::AppPaths::from_config_dir(dir.path()))
            .unwrap();
    let (account, folder) = db
        .write(|store| {
            let account = seed_account(store);
            let folder = jmap_mailbox_to_folder(account, &mailbox("inbox", "Inbox", Some("inbox")));
            store.upsert_folder(&folder)?;
            Ok((account, folder))
        })
        .await
        .unwrap();
    let folder_id = folder.id;
    let folders = std::collections::HashMap::from([("inbox".to_owned(), folder)]);
    let payload = serde_json::json!({"methodResponses":[["Email/get",{"list":[
        {"id":"child","mailboxIds":{"inbox":true},"subject":"Different child","messageId":["child@example.test"],"references":["late@example.test"]},
        {"id":"parent","mailboxIds":{"inbox":true},"subject":"Different parent","messageId":["late@example.test"]}
    ]},"email-get"]]});
    let source = FakeJmapSource {
        emails: mailbox_backends::jmap::parse_email_get_response(&payload).unwrap(),
        email_state: "baseline".into(),
        pages: StdMutex::new(vec![vec!["child".into(), "parent".into()]]),
        changes: Some(JmapChanges {
            new_state: "delta".into(),
            has_more_changes: false,
            created: Vec::new(),
            updated: Vec::new(),
            destroyed: Vec::new(),
            cannot_calculate_changes: false,
        }),
        ..Default::default()
    };
    sync_jmap_account(&db, &source, account, &folders, || false)
        .await
        .unwrap();
    let threads = db
        .read(move |store| store.list_thread_summaries_by_folder(folder_id, 10, 0))
        .await
        .unwrap();
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].message_count, 2);
}
