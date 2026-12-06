use super::*;

#[tokio::test]
async fn imap_backend_lists_cached_envelopes_with_local_ids() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, folder) = seed_account_folder(&store);
    let message = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account.id,
        folder_id: folder.id,
        from: EmailAddress {
            display_name: Some("Alice".to_owned()),
            address: "alice@example.com".to_owned(),
        },
        subject: "cached".to_owned(),
        snippet: "cached".to_owned(),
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
    };
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    let backend = backend(account.id, store, FakeBackendSource::default());

    let folders = backend.list_folders().await.expect("folders list");
    let messages = backend
        .fetch_envelopes(folder.id, 0, 10)
        .await
        .expect("envelopes list");

    assert_eq!(folders, vec![folder]);
    assert_eq!(messages, vec![message]);
}

#[tokio::test]
async fn imap_backend_fetches_body_through_uid_mapping() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, folder) = seed_account_folder(&store);
    let message_id = seed_message_mapping(&store, account.id, folder.id, 7);
    let source = FakeBackendSource::default();
    source.set_body_bytes(b"remote body\x80\xff");
    let backend = backend(account.id, store, source.clone());

    let body = backend
        .fetch_message_body(message_id)
        .await
        .expect("body fetches");

    assert_eq!(body, b"remote body\x80\xff");
    assert_eq!(source.body_requests(), vec![("INBOX".to_owned(), 7, 9)]);

    source.set_remote_uid_validity("INBOX", 10);
    assert!(matches!(backend.fetch_message_body(message_id).await,
        Err(AppError::Network { code, retryable: true, .. }) if code == "IMAP_UIDVALIDITY_CHANGED_REQUIRES_RESYNC"
    ));
    assert_eq!(source.body_requests(), vec![("INBOX".to_owned(), 7, 9)]);
}

#[tokio::test]
async fn imap_body_is_discarded_if_its_local_mapping_changes_in_flight() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, folder) = seed_account_folder(&store);
    let message_id = seed_message_mapping(&store, account.id, folder.id, 7);
    let source = FakeBackendSource::default();
    source.set_body_bytes(b"old body");
    let backend = backend(account.id, store, source.clone());
    source.remap_during_body_fetch(
        Arc::clone(&backend.store),
        ImapMessageUid {
            account_id: account.id,
            folder_id: folder.id,
            message_id,
            uid_validity: 10,
            uid: 7,
        },
    );

    assert!(matches!(backend.fetch_message_body(message_id).await,
        Err(AppError::Network { code, retryable: true, .. }) if code == "IMAP_BODY_MAPPING_CHANGED_REQUIRES_RESYNC"
    ));
}

#[tokio::test]
async fn imap_text_bodies_keep_healthy_folders_when_a_uid_namespace_is_stale() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, folder) = seed_account_folder(&store);
    let archive = Folder {
        id: Uuid::new_v4(),
        name: "Archive".to_owned(),
        path: "Archive".to_owned(),
        ..folder.clone()
    };
    store.insert_folder(&archive).expect("archive inserts");
    let stale = seed_message_mapping(&store, account.id, folder.id, 7);
    let fresh = seed_message_mapping(&store, account.id, folder.id, 18);
    store
        .upsert_imap_message_uid(&ImapMessageUid {
            account_id: account.id,
            folder_id: folder.id,
            message_id: fresh,
            uid_validity: 10,
            uid: 7,
        })
        .expect("same UID is valid in the new namespace");
    let healthy = seed_message_mapping(&store, account.id, archive.id, 7);
    let source = FakeBackendSource::default();
    source.set_remote_uid_validity("INBOX", 10);
    let backend = backend(account.id, store, source);

    let results = backend
        .fetch_text_bodies(&[fresh, healthy, stale])
        .await
        .unwrap();
    assert_eq!(
        results.iter().map(|(id, _)| *id).collect::<HashSet<_>>(),
        HashSet::from([fresh, healthy])
    );
    assert!(
        results
            .iter()
            .all(|(_, row)| row.raw.as_deref() == Some(&b"remote text"[..]))
    );
    assert!(matches!(backend.fetch_text_bodies(&[stale]).await,
        Err(AppError::Network { code, retryable: true, .. }) if code == "IMAP_UIDVALIDITY_CHANGED_REQUIRES_RESYNC"
    ));
}

#[tokio::test]
async fn imap_backend_sets_remote_flags_and_updates_local_cache() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, folder) = seed_account_folder(&store);
    let message_id = seed_message_mapping(&store, account.id, folder.id, 11);
    let source = FakeBackendSource::default();
    let backend = backend(account.id, store, source.clone());

    backend
        .set_flags(
            message_id,
            FlagPatch {
                seen: Some(true),
                flagged: Some(true),
                custom_keywords: vec!["$Junk".to_owned()],
                remove_custom_keywords: vec!["$NotJunk".to_owned()],
            },
        )
        .await
        .expect("flags set");

    let store = lock_store(&backend.store).expect("store locks");
    let envelope = store
        .list_message_envelopes_by_folder(folder.id, 10, 0)
        .expect("messages list")
        .pop()
        .expect("message exists");
    assert!(envelope.seen);
    assert!(envelope.flagged);
    assert_eq!(
        source.flag_requests(),
        vec![
            ("INBOX".to_owned(), 11, "\\Seen".to_owned(), true, 9),
            ("INBOX".to_owned(), 11, "\\Flagged".to_owned(), true, 9),
            ("INBOX".to_owned(), 11, "$Junk".to_owned(), true, 9),
            ("INBOX".to_owned(), 11, "$NotJunk".to_owned(), false, 9),
        ]
    );
}

#[tokio::test]
async fn imap_backend_stale_namespace_leaves_read_flag_untouched() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, folder) = seed_account_folder(&store);
    let message_id = seed_message_mapping(&store, account.id, folder.id, 11);
    let source = FakeBackendSource::default();
    source.set_remote_uid_validity("INBOX", 10);
    let backend = backend(account.id, store, source.clone());
    let error = backend
        .set_flags(
            message_id,
            FlagPatch {
                seen: Some(true),
                ..FlagPatch::default()
            },
        )
        .await
        .unwrap_err();

    assert!(
        matches!(error, AppError::Network { code, retryable: true, .. } if code == "IMAP_UIDVALIDITY_CHANGED_REQUIRES_RESYNC")
    );
    assert!(source.flag_requests().is_empty());
    assert!(
        !lock_store(&backend.store)
            .unwrap()
            .message_envelope(message_id)
            .unwrap()
            .seen
    );
}

#[tokio::test]
async fn imap_backend_moves_remote_uid_and_updates_local_folder() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, folder) = seed_account_folder(&store);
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
    let message_id = seed_message_mapping(&store, account.id, folder.id, 17);
    let source = FakeBackendSource::default();
    let backend = backend(account.id, store, source.clone());

    let receipt = backend
        .move_message(message_id, archive.id)
        .await
        .expect("message moves");

    assert_eq!(
        receipt,
        MoveReceipt {
            message_id,
            target_folder_id: archive.id,
            new_uid: None,
        }
    );
    let store = lock_store(&backend.store).expect("store locks");
    let envelope = store.message_envelope(message_id).expect("message exists");
    assert_eq!(envelope.folder_id, archive.id);
    assert_eq!(
        store
            .imap_uid_by_message_id(message_id)
            .expect("mapping lookup succeeds"),
        None
    );
    assert_eq!(
        source.move_requests(),
        vec![("INBOX".to_owned(), 17, "Archive".to_owned())]
    );
}

#[tokio::test]
async fn imap_backend_rewrites_uid_mapping_when_move_reports_new_uid() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, folder) = seed_account_folder(&store);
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
    let message_id = seed_message_mapping(&store, account.id, folder.id, 17);
    let source = FakeBackendSource::default();
    source.set_move_new_uid(88, 3);
    let backend = backend(account.id, store, source);

    let receipt = backend
        .move_message(message_id, archive.id)
        .await
        .expect("message moves");
    assert_eq!(receipt.new_uid, Some(88));

    let store = lock_store(&backend.store).expect("store locks");
    let mapping = store
        .imap_uid_by_message_id(message_id)
        .expect("mapping lookup succeeds")
        .expect("mapping kept");
    assert_eq!(mapping.folder_id, archive.id);
    assert_eq!(mapping.uid, 88);
    assert_eq!(mapping.uid_validity, 3);
}

#[tokio::test]
async fn imap_backend_rejects_cross_account_move_before_remote_write() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let (account, folder) = seed_account_folder(&store);
    let other_account = Account {
        id: Uuid::new_v4(),
        email: "other@example.com".to_owned(),
        display_name: "Other".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let other_folder = Folder {
        id: Uuid::new_v4(),
        account_id: other_account.id,
        name: "Other Inbox".to_owned(),
        path: "INBOX".to_owned(),
        special_use: Some(SpecialUse::Inbox),
        subscribed: true,
        parent_id: None,
    };
    store
        .insert_account(&other_account)
        .expect("other account inserts");
    store
        .insert_folder(&other_folder)
        .expect("other folder inserts");
    let message_id = seed_message_mapping(&store, account.id, folder.id, 19);
    let source = FakeBackendSource::default();
    let backend = backend(account.id, store, source.clone());

    let error = backend
        .move_message(message_id, other_folder.id)
        .await
        .expect_err("cross-account move rejected");

    assert!(matches!(error, AppError::Validation { .. }));
    assert!(source.move_requests().is_empty());
}
