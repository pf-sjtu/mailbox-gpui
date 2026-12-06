use super::*;

#[tokio::test]
async fn first_sync_fetches_new_uids_and_advances_cursor() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, folder) = seed_account_folder(&store);
    let source = FakeImapSource::new(
        ImapMailboxStatus {
            exists: 2,
            uid_validity: Some(9),
            uid_next: Some(3),
            highest_modseq: Some(50),
        },
        vec![envelope("INBOX", 1, "one"), envelope("INBOX", 2, "two")],
    );

    let report = sync_imap_folder_incremental(&store, &source, &request(account.id, &folder, 10))
        .await
        .expect("sync succeeds");

    assert_eq!(report.inserted, 2);
    assert_eq!(report.state.uid_next, Some(3));
    assert!(
        store
            .message_id_by_imap_uid(account.id, folder.id, 9, 2)
            .expect("uid lookup succeeds")
            .is_some()
    );
}

#[tokio::test]
async fn service_search_sync_commits_bounded_batches_and_cursor() {
    let temp = tempfile::tempdir().expect("temp dir");
    let service =
        DbService::open_app(&AppPaths::from_config_dir(temp.path())).expect("service opens");
    let setup = service.clone();
    let (account, folder) = setup
        .write(|store| {
            let (account, folder) = seed_account_folder(store);
            Ok((account, folder))
        })
        .await
        .expect("seeds");
    let mut sized = envelope("INBOX", 2, "two");
    let large_size = (1_u64 << 32) + 1234;
    sized.wire_size = Some(large_size);
    let source = FakeImapSource::new(
        ImapMailboxStatus {
            exists: 3,
            uid_validity: Some(9),
            uid_next: Some(4),
            highest_modseq: Some(11),
        },
        vec![
            envelope("INBOX", 1, "one"),
            sized,
            envelope("INBOX", 3, "three"),
        ],
    );
    let mut sync_request = request(account.id, &folder, 2);
    sync_request.initial_lookback_days = Some(30);
    let report = sync_imap_folder_with_service(&service, &source, &sync_request)
        .await
        .expect("service sync");
    assert_eq!(report.inserted, 3);
    assert_eq!(report.state.uid_next, Some(4));
    let account_id = account.id;
    let folder_id = folder.id;
    let (count, wire_size, intent_count) = service
        .read(move |store| {
            let mappings = store.imap_uids_by_folder(account_id, folder_id, 9)?;
            let sized = mappings.iter().find(|mapping| mapping.uid == 2).unwrap();
            let message = store.message_envelope(sized.message_id)?;
            assert!(!message.seen && !message.flagged);
            Ok((
                mappings.len(),
                store.imap_message_wire_size(sized.message_id)?,
                store.list_pending_notification_intents(100)?.len(),
            ))
        })
        .await
        .expect("read mappings");
    assert_eq!(count, 3);
    assert_eq!(wire_size, Some(large_size));
    assert!(source.history_fetches.lock().unwrap().is_empty());
    assert_eq!(source.ranges(), [(1, 2), (3, 3)]);
    let repeated = sync_imap_folder_with_service(&service, &source, &sync_request)
        .await
        .unwrap();
    assert_eq!(repeated.inserted, 0);
    assert!(source.history_fetches.lock().unwrap().is_empty());
    assert_eq!(source.ranges(), [(1, 2), (3, 3)]);
    service
        .read(move |store| {
            assert_eq!(
                store.imap_uids_by_folder(account_id, folder_id, 9)?.len(),
                count
            );
            assert_eq!(
                store.list_pending_notification_intents(100)?.len(),
                intent_count
            );
            assert!(store.list_pending_outbox_operations(100)?.is_empty());
            for mapping in store.imap_uids_by_folder(account_id, folder_id, 9)? {
                let message = store.message_envelope(mapping.message_id)?;
                assert!(!message.seen && !message.flagged);
            }
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn service_uidvalidity_reset_keeps_expected_cursor_for_cas_commit() {
    let temp = tempfile::tempdir().expect("temp dir");
    let service =
        DbService::open_app(&AppPaths::from_config_dir(temp.path())).expect("service opens");
    let (account, folder) = service
        .write(|store| {
            let (account, folder) = seed_account_folder(store);
            store.upsert_imap_folder_state(
                account.id,
                &ImapFolderState {
                    folder_id: folder.id,
                    uid_validity: Some(8),
                    uid_next: Some(50),
                    highest_modseq: None,
                    cursor_json: r#"{"last_uid":49}"#.to_owned(),
                    error_json: None,
                },
            )?;
            Ok((account, folder))
        })
        .await
        .expect("seeds");
    let source = FakeImapSource::new(
        ImapMailboxStatus {
            exists: 1,
            uid_validity: Some(9),
            uid_next: Some(2),
            highest_modseq: None,
        },
        vec![envelope("INBOX", 1, "replacement")],
    );
    let report =
        sync_imap_folder_with_service(&service, &source, &request(account.id, &folder, 10))
            .await
            .expect("reset commits through CAS");
    assert!(report.uidvalidity_reset);
    assert_eq!(report.state.uid_validity, Some(9));
    assert_eq!(report.state.uid_next, Some(2));
}

#[tokio::test]
async fn first_search_sync_fetches_all_matching_uids_before_advancing_cursor() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, folder) = seed_account_folder(&store);
    store
        .upsert_imap_folder_state(
            account.id,
            &ImapFolderState {
                folder_id: folder.id,
                uid_validity: Some(8),
                uid_next: Some(1),
                highest_modseq: None,
                cursor_json: r#"{"last_uid":0}"#.to_owned(),
                error_json: None,
            },
        )
        .expect("state seeds");
    let envelopes: Vec<_> = (1..=501)
        .map(|uid| envelope("INBOX", uid, &format!("message-{uid}")))
        .collect();
    let source = FakeImapSource::new(
        ImapMailboxStatus {
            exists: 501,
            uid_validity: Some(9),
            uid_next: Some(502),
            highest_modseq: Some(50),
        },
        envelopes,
    );
    let mut sync_request = request(account.id, &folder, 10);
    sync_request.initial_lookback_days = Some(30);

    let report = sync_imap_folder_incremental(&store, &source, &sync_request)
        .await
        .expect("sync succeeds");

    assert_eq!(report.inserted, 501);
    assert_eq!(report.state.uid_next, Some(502));
    assert!(
        store
            .message_id_by_imap_uid(account.id, folder.id, 9, 1)
            .expect("uid lookup succeeds")
            .is_some()
    );
    assert!(
        store
            .message_id_by_imap_uid(account.id, folder.id, 9, 501)
            .expect("uid lookup succeeds")
            .is_some()
    );
}

#[test]
fn search_since_limit_is_unbounded_for_backfill_and_catch_up() {
    assert_eq!(search_since_max_uids(true, false, false), None);
    assert_eq!(search_since_max_uids(false, true, false), None);
    assert_eq!(search_since_max_uids(false, false, true), None);
    assert_eq!(search_since_max_uids(false, false, false), Some(400));
}

#[test]
fn truncated_search_cursor_stops_after_maximum_fetched_uid() {
    assert_eq!(cursor_uid_next(true, 1_000, Some(900)), 901);
    assert_eq!(cursor_uid_next(true, 1_000, Some(999)), 1_000);
    assert_eq!(cursor_uid_next(false, 1_000, Some(900)), 1_000);
}

#[tokio::test]
async fn history_scan_preserves_forward_cursor_and_examine_upper_bound() {
    let store = MailboxStore::open(":memory:").expect("store");
    let (account, folder) = seed_account_folder(&store);
    store
        .upsert_imap_folder_state(account.id, &folder_state(folder.id, 9, 3, None, 2))
        .expect("forward cursor");
    let source = FakeImapSource::new(
        ImapMailboxStatus {
            exists: 2,
            uid_validity: Some(9),
            uid_next: Some(8),
            highest_modseq: None,
        },
        vec![
            envelope("INBOX", 2, "old"),
            envelope("INBOX", 7, "history"),
            envelope("INBOX", 8, "arrived after EXAMINE"),
        ],
    );
    let mut request = request(account.id, &folder, 1);
    request.initial_lookback_days = Some(30);
    request.history_backfill = true;
    let result = sync_imap_folder_incremental(&store, &source, &request)
        .await
        .expect("history");
    assert_eq!(result.state.uid_next, Some(3));
    assert_eq!(result.inserted, 2);
    assert_eq!(
        store.imap_reconcile_uids(account.id, folder.id, 9).unwrap(),
        [2, 7]
    );
    let retried = sync_imap_folder_incremental(&store, &source, &request)
        .await
        .expect("repeat history");
    assert_eq!(retried.inserted, 0);
    assert_eq!(retried.skipped_existing, 2);
    assert_eq!(retried.state.uid_next, Some(3));
    assert_eq!(*source.history_fetches.lock().unwrap(), [vec![2], vec![7]]);
}

#[tokio::test]
async fn resumed_sync_starts_from_persisted_uidnext() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, folder) = seed_account_folder(&store);
    store
        .upsert_imap_folder_state(
            account.id,
            &ImapFolderState {
                folder_id: folder.id,
                uid_validity: Some(9),
                uid_next: Some(3),
                highest_modseq: Some(50),
                cursor_json: r#"{"last_uid":2}"#.to_owned(),
                error_json: None,
            },
        )
        .expect("state seeds");
    let source = FakeImapSource::new(
        ImapMailboxStatus {
            exists: 3,
            uid_validity: Some(9),
            uid_next: Some(4),
            highest_modseq: Some(60),
        },
        vec![envelope("INBOX", 3, "three")],
    );

    let report = sync_imap_folder_incremental(&store, &source, &request(account.id, &folder, 10))
        .await
        .expect("sync succeeds");

    assert_eq!(report.inserted, 1);
    assert_eq!(source.ranges(), vec![(3, 3)]);
}

#[tokio::test]
async fn uidvalidity_change_restarts_from_uid_one() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, folder) = seed_account_folder(&store);
    store
        .upsert_imap_folder_state(
            account.id,
            &ImapFolderState {
                folder_id: folder.id,
                uid_validity: Some(8),
                uid_next: Some(50),
                highest_modseq: None,
                cursor_json: r#"{"last_uid":49}"#.to_owned(),
                error_json: None,
            },
        )
        .expect("state seeds");
    let source = FakeImapSource::new(
        ImapMailboxStatus {
            exists: 2,
            uid_validity: Some(9),
            uid_next: Some(3),
            highest_modseq: None,
        },
        vec![envelope("INBOX", 1, "reset-one")],
    );

    let report = sync_imap_folder_incremental(&store, &source, &request(account.id, &folder, 10))
        .await
        .expect("sync succeeds");

    assert!(report.uidvalidity_reset);
    assert_eq!(source.ranges(), vec![(1, 2)]);
}
