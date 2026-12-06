use super::*;
use crate::imap::sync::{build_folder_consumer, finalize_folder_cycle};

#[tokio::test]
async fn b5b_db_reconciliation_preserves_forward_cursor_and_rejects_stale_uid_epoch() {
    let temp = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(temp.path());
    let db = DbService::open_app(&paths).unwrap();
    let (account, folder, missing, kept) = db
        .write(|store| {
            let (account, folder) = seed_account_folder(store);
            let missing = seed_message_mapping(store, account.id, folder.id, 3);
            let kept = seed_message_mapping(store, account.id, folder.id, 5);
            store.upsert_imap_folder_state(
                account.id,
                &folder_state(folder.id, 9, 6, Some(50), 5),
            )?;
            Ok((account, folder, missing, kept))
        })
        .await
        .unwrap();
    let req = request(account.id, &folder, 10);
    let flags = uid_flags("INBOX", 5, true, true);
    let status = ImapMailboxStatus {
        exists: 7,
        uid_validity: Some(9),
        uid_next: Some(12),
        highest_modseq: Some(60),
    };
    let stale = FakeImapSource::with_flags(
        ImapMailboxStatus {
            uid_validity: Some(10),
            ..status.clone()
        },
        Vec::new(),
    );
    let error = reconcile_imap_folder_with_service(&db, &stale, &req)
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("IMAP_UIDVALIDITY_CHANGED_REQUIRES_RESYNC")
    );
    assert!(stale.flag_ranges().is_empty());
    let store = MailboxStore::open_app_database(&paths).unwrap();
    assert!(store.message_envelope(missing).is_ok());
    assert!(!store.message_envelope(kept).unwrap().seen);

    let source = FakeImapSource::with_flags(status, vec![flags]);
    let report = reconcile_imap_folder_with_service(&db, &source, &req)
        .await
        .unwrap();
    assert_eq!((report.deleted, report.flags_replayed), (1, 1));
    assert!(report.condstore_replayed);
    assert_eq!(report.state.uid_next, Some(6));
    assert_eq!(report.state.highest_modseq, Some(60));
    assert_eq!(source.flag_ranges(), [(3, 5, None), (3, 5, Some(50))]);
    drop(store);
    let reopened = MailboxStore::open_app_database(&paths).unwrap();
    assert!(reopened.message_envelope(missing).is_err());
    let retained = reopened.message_envelope(kept).unwrap();
    assert!(retained.seen && retained.flagged);
    let committed = reopened
        .imap_folder_state(account.id, folder.id)
        .unwrap()
        .unwrap();
    assert_eq!(committed.uid_next, Some(6));
    assert_eq!(committed.uid_validity, Some(9));
    assert_eq!(committed.highest_modseq, Some(60));
}

#[tokio::test]
async fn b5b_empty_local_reconciliation_does_not_skip_the_first_envelope_fetch() {
    let temp = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_config_dir(temp.path());
    let db = DbService::open_app(&paths).unwrap();
    let (account, folder) = db
        .write(|store| Ok(seed_account_folder(store)))
        .await
        .unwrap();
    let status = ImapMailboxStatus {
        exists: 44,
        uid_validity: Some(9),
        uid_next: Some(45),
        highest_modseq: None,
    };
    let source = FakeImapSource::with_flags(status, Vec::new());
    let report =
        reconcile_imap_folder_with_service(&db, &source, &request(account.id, &folder, 10))
            .await
            .unwrap();
    assert_eq!((report.deleted, report.flags_replayed), (0, 0));
    assert!(!report.condstore_replayed);
    assert!(source.flag_ranges().is_empty());
    let store = MailboxStore::open_app_database(&paths).unwrap();
    let state = store
        .imap_folder_state(account.id, folder.id)
        .unwrap()
        .unwrap();
    assert_eq!(state.uid_validity, Some(9));
    assert_eq!(state.uid_next, Some(1));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&state.cursor_json).unwrap()["last_uid"],
        0
    );
}

#[tokio::test]
async fn stale_legacy_modseq_is_trusted_only_after_full_commit_and_never_after_uidvalidity_change()
{
    let temp = tempfile::tempdir().expect("temp");
    let db = DbService::open_app(&AppPaths::from_config_dir(temp.path())).expect("service opens");
    let (account, folder) = db
        .write(|store| {
            let (account, folder) = seed_account_folder(store);
            store.upsert_imap_folder_state(
                account.id,
                &folder_state(folder.id, 9, 2, Some(40), 1),
            )?;
            Ok((account, folder))
        })
        .await
        .expect("seed legacy cursor");
    let request = request(account.id, &folder, 10);
    let status = ImapMailboxStatus {
        exists: 2,
        uid_validity: Some(9),
        uid_next: Some(3),
        highest_modseq: Some(50),
    };
    let mut consumer = build_folder_consumer(&db, &request, true).await.unwrap();
    assert!(matches!(
        consumer.begin(&status).await.unwrap(),
        ImapFetchDirective::UidTail { start_uid: 2 }
    ));
    consumer
        .consume(vec![envelope("INBOX", 2, "new")])
        .await
        .unwrap();
    assert_eq!(
        consumer.verified_reconcile_plan().unwrap().unwrap().since,
        None
    );
    let account_id = account.id;
    let folder_id = folder.id;
    let tentative = db
        .read(move |store| store.imap_folder_state(account_id, folder_id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(tentative.uid_next, Some(3));
    assert_eq!(tentative.highest_modseq, None);

    let outcome = FolderCycleOutcome {
        status: status.clone(),
        all_flags: Vec::new(),
        changed_flags: None,
        verified_reconciliation: Some(VerifiedImapReconciliation::Full {
            upper: 2,
            flags: [1, 2]
                .map(|uid| ImapUidFlags {
                    mailbox: "INBOX".to_owned(),
                    uid,
                    seen: true,
                    flagged: false,
                })
                .to_vec(),
        }),
    };
    let (synced, reconciled) = finalize_folder_cycle(&db, &request, consumer, outcome, true)
        .await
        .unwrap();
    assert_eq!(reconciled_modseq(&synced.state), Some(50));
    let reconciled = reconciled.unwrap().unwrap();
    assert_eq!(reconciled.flags_replayed, 1);
    assert_eq!(
        serde_json::to_value(&reconciled).unwrap()["verified_mode"],
        "full"
    );
    let mut subsequent = build_folder_consumer(&db, &request, true).await.unwrap();
    let next_snapshot = ImapMailboxStatus {
        highest_modseq: Some(51),
        ..status.clone()
    };
    subsequent.begin(&next_snapshot).await.unwrap();
    assert_eq!(
        subsequent.verified_reconcile_plan().unwrap().unwrap().since,
        Some(50)
    );
    let mut reset = build_folder_consumer(&db, &request, true).await.unwrap();
    let new_epoch = ImapMailboxStatus {
        uid_validity: Some(10),
        ..status
    };
    reset.begin(&new_epoch).await.unwrap();
    assert!(reset.uidvalidity_reset);
    assert!(reset.verified_reconcile_plan().unwrap().is_none());
}

#[tokio::test]
async fn verified_qresync_report_follows_committed_vanished_and_checkpoint() {
    let temp = tempfile::tempdir().expect("temp");
    let db = DbService::open_app(&AppPaths::from_config_dir(temp.path())).expect("service opens");
    let (account, folder, removed) = db
        .write(|store| {
            let (account, folder) = seed_account_folder(store);
            let removed = seed_message_mapping(store, account.id, folder.id, 2);
            let mut state = folder_state(folder.id, 9, 3, Some(50), 2);
            set_reconciled_modseq(&mut state, Some(50));
            store.upsert_imap_folder_state(account.id, &state)?;
            Ok((account, folder, removed))
        })
        .await
        .unwrap();
    let request = request(account.id, &folder, 10);
    let status = ImapMailboxStatus {
        exists: 1,
        uid_validity: Some(9),
        uid_next: Some(3),
        highest_modseq: Some(51),
    };
    let mut consumer = build_folder_consumer(&db, &request, true).await.unwrap();
    consumer.begin(&status).await.unwrap();
    let outcome = FolderCycleOutcome {
        status,
        all_flags: Vec::new(),
        changed_flags: None,
        verified_reconciliation: Some(VerifiedImapReconciliation::Delta {
            vanished: vec![2..=2],
            flags: Vec::new(),
        }),
    };
    let (synced, reconciled) = finalize_folder_cycle(&db, &request, consumer, outcome, true)
        .await
        .unwrap();
    let reconciled = reconciled.unwrap().unwrap();
    assert_eq!(reconciled.deleted, 1);
    assert_eq!(reconciled_modseq(&synced.state), Some(51));
    assert_eq!(
        serde_json::to_value(reconciled).unwrap()["verified_mode"],
        "qresync"
    );
    assert!(
        db.read(move |store| store.imap_uid_by_message_id(removed))
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn reconcile_deletes_local_messages_missing_on_server() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, folder) = seed_account_folder(&store);
    let missing_id = seed_message_mapping(&store, account.id, folder.id, 1);
    let kept_id = seed_message_mapping(&store, account.id, folder.id, 2);
    store
        .upsert_imap_folder_state(
            account.id,
            &ImapFolderState {
                folder_id: folder.id,
                uid_validity: Some(9),
                uid_next: Some(3),
                highest_modseq: None,
                cursor_json: r#"{"last_uid":2}"#.to_owned(),
                error_json: None,
            },
        )
        .expect("state seeds");
    let source = FakeImapSource::with_flags(
        ImapMailboxStatus {
            exists: 1,
            uid_validity: Some(9),
            uid_next: Some(3),
            highest_modseq: None,
        },
        vec![uid_flags("INBOX", 2, true, false)],
    );

    let report = reconcile_imap_folder_changes(&store, &source, &request(account.id, &folder, 10))
        .await
        .expect("reconcile succeeds");

    assert_eq!(report.deleted, 1);
    assert!(
        store
            .imap_uid_by_message_id(missing_id)
            .expect("mapping lookup succeeds")
            .is_none()
    );
    assert!(
        store
            .imap_uid_by_message_id(kept_id)
            .expect("mapping lookup succeeds")
            .is_some()
    );
    assert_eq!(source.flag_ranges(), vec![(1, 2, None)]);
}

#[tokio::test]
async fn reconcile_replays_condstore_flag_changes() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, folder) = seed_account_folder(&store);
    let message_id = seed_message_mapping(&store, account.id, folder.id, 7);
    store
        .upsert_imap_folder_state(
            account.id,
            &ImapFolderState {
                folder_id: folder.id,
                uid_validity: Some(9),
                uid_next: Some(8),
                highest_modseq: Some(50),
                cursor_json: r#"{"last_uid":7}"#.to_owned(),
                error_json: None,
            },
        )
        .expect("state seeds");
    let source = FakeImapSource::with_flags(
        ImapMailboxStatus {
            exists: 1,
            uid_validity: Some(9),
            uid_next: Some(12),
            highest_modseq: Some(60),
        },
        vec![uid_flags("INBOX", 7, true, true)],
    );

    let report = reconcile_imap_folder_changes(&store, &source, &request(account.id, &folder, 10))
        .await
        .expect("reconcile succeeds");

    let envelope = store
        .list_message_envelopes_by_folder(folder.id, 10, 0)
        .expect("messages list")
        .into_iter()
        .find(|message| message.id == message_id)
        .expect("message exists");
    assert!(report.condstore_replayed);
    assert_eq!(report.state.uid_next, Some(8));
    assert_eq!(report.flags_replayed, 1);
    assert!(envelope.seen);
    assert!(envelope.flagged);
    // 对账只查本地 UID 集合，不再扫 1..UIDNEXT
    assert_eq!(source.flag_ranges(), vec![(7, 7, None), (7, 7, Some(50))]);
}

#[tokio::test]
async fn idle_trigger_runs_incremental_sync_for_matching_folder() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, folder) = seed_account_folder(&store);
    let source = FakeImapSource::new(
        ImapMailboxStatus {
            exists: 1,
            uid_validity: Some(9),
            uid_next: Some(2),
            highest_modseq: None,
        },
        vec![envelope("INBOX", 1, "idle")],
    );

    let report = sync_imap_folder_from_idle_trigger(
        &store,
        &source,
        &request(account.id, &folder, 10),
        IdleSyncTrigger {
            folder_id: folder.id,
            reason: mailbox_backends::IdleSyncReason::ServerPush,
        },
    )
    .await
    .expect("idle trigger syncs");

    assert_eq!(report.inserted, 1);
}
