use super::*;

fn wire_mapping_fixture() -> (MailboxStore, ImapMessageUid) {
    let store = MailboxStore::open(":memory:").unwrap();
    let (account, folder, message) = seed_account_folder_message(&store);
    store
        .upsert_imap_folder_state(
            account.id,
            &ImapFolderState {
                folder_id: folder.id,
                uid_validity: Some(42),
                uid_next: Some(2),
                highest_modseq: None,
                cursor_json: "{}".into(),
                error_json: None,
            },
        )
        .unwrap();
    let mapping = ImapMessageUid {
        account_id: account.id,
        folder_id: folder.id,
        message_id: message.id,
        uid_validity: 42,
        uid: 1,
    };
    store.upsert_imap_message_uid(&mapping).unwrap();
    (store, mapping)
}

#[test]
fn verified_wire_metadata_distinguishes_unknown_size_from_absent_mapping() {
    let (store, mapping) = wire_mapping_fixture();
    assert_eq!(
        store.imap_message_wire_metadata(Uuid::new_v4()).unwrap(),
        None
    );
    assert_eq!(
        store
            .imap_message_wire_metadata(mapping.message_id)
            .unwrap(),
        Some((mapping.account_id, None))
    );
    assert_eq!(
        store.imap_message_wire_size(mapping.message_id).unwrap(),
        None
    );
    assert!(
        store
            .record_verified_imap_wire_size(&mapping, 1_u64 << 32)
            .unwrap()
    );
    assert_eq!(
        store
            .imap_message_wire_metadata(mapping.message_id)
            .unwrap(),
        Some((mapping.account_id, Some(1_u64 << 32)))
    );
    assert_eq!(
        store.imap_message_wire_size(mapping.message_id).unwrap(),
        Some(1_u64 << 32)
    );
}

#[test]
fn verified_wire_size_rejects_changed_uid_namespace_and_any_changed_coordinate() {
    let (store, expected) = wire_mapping_fixture();
    let current = ImapMessageUid {
        uid: 2,
        ..expected.clone()
    };
    store.upsert_imap_message_uid(&current).unwrap();
    assert!(!store.record_verified_imap_wire_size(&expected, 99).unwrap());
    assert!(
        store
            .record_verified_imap_wire_size(&current, i64::MAX as u64)
            .unwrap()
    );
    for stale in [
        ImapMessageUid {
            account_id: Uuid::new_v4(),
            ..current.clone()
        },
        ImapMessageUid {
            folder_id: Uuid::new_v4(),
            ..current.clone()
        },
        ImapMessageUid {
            message_id: Uuid::new_v4(),
            ..current.clone()
        },
        ImapMessageUid {
            uid_validity: 43,
            ..current.clone()
        },
    ] {
        assert!(!store.record_verified_imap_wire_size(&stale, 88).unwrap());
    }
    assert_eq!(
        store.imap_message_wire_size(current.message_id).unwrap(),
        Some(i64::MAX as u64)
    );
    assert!(
        store
            .record_verified_imap_wire_size(&current, i64::MAX as u64 + 1)
            .is_err()
    );
    assert_eq!(
        store.imap_message_wire_size(current.message_id).unwrap(),
        Some(i64::MAX as u64)
    );
    store
        .upsert_imap_folder_state(
            current.account_id,
            &ImapFolderState {
                folder_id: current.folder_id,
                uid_validity: Some(43),
                uid_next: Some(2),
                highest_modseq: None,
                cursor_json: "{}".into(),
                error_json: None,
            },
        )
        .unwrap();
    assert_eq!(
        store
            .imap_message_wire_metadata(current.message_id)
            .unwrap(),
        None
    );
    assert!(!store.record_verified_imap_wire_size(&current, 77).unwrap());
}

#[test]
fn verified_wire_size_preserves_optimistic_move_but_rejects_changed_remote_mapping() {
    let (store, mapping) = wire_mapping_fixture();
    let target = Folder {
        id: Uuid::new_v4(),
        account_id: mapping.account_id,
        name: "Archive".into(),
        path: "Archive".into(),
        special_use: Some(SpecialUse::Archive),
        subscribed: true,
        parent_id: None,
    };
    store.insert_folder(&target).unwrap();
    store
        .move_message_to_folder_with_outbox(mapping.message_id, target.id, &[])
        .unwrap();
    assert!(store.record_verified_imap_wire_size(&mapping, 123).unwrap());
    assert_eq!(
        store
            .imap_message_wire_metadata(mapping.message_id)
            .unwrap(),
        Some((mapping.account_id, Some(123)))
    );
    store
        .upsert_imap_folder_state(
            mapping.account_id,
            &ImapFolderState {
                folder_id: target.id,
                uid_validity: Some(43),
                uid_next: Some(9),
                highest_modseq: None,
                cursor_json: "{}".into(),
                error_json: None,
            },
        )
        .unwrap();
    let changed = ImapMessageUid {
        folder_id: target.id,
        uid_validity: 43,
        uid: 8,
        ..mapping.clone()
    };
    store.upsert_imap_message_uid(&changed).unwrap();
    assert!(!store.record_verified_imap_wire_size(&mapping, 999).unwrap());
    assert_eq!(
        store
            .imap_message_wire_metadata(mapping.message_id)
            .unwrap(),
        Some((mapping.account_id, None))
    );
    assert!(store.record_verified_imap_wire_size(&changed, 321).unwrap());
    assert_eq!(
        store.imap_message_wire_size(mapping.message_id).unwrap(),
        Some(321)
    );
}

#[test]
fn sized_imap_accepts_u64_sql_boundaries_and_rolls_back_overflow_batch() {
    let store = MailboxStore::open(":memory:").unwrap();
    let (account, folder, _) = seed_account_folder_message(&store);
    let state = ImapFolderState {
        folder_id: folder.id,
        uid_validity: Some(42),
        uid_next: Some(3),
        highest_modseq: None,
        cursor_json: "{\"last_uid\":2}".into(),
        error_json: None,
    };
    let mut rows = Vec::new();
    for (uid, size) in [(1, 1_u64 << 32), (2, i64::MAX as u64)] {
        let envelope = message(account.id, folder.id, "large");
        let mapping = ImapMessageUid {
            account_id: account.id,
            folder_id: folder.id,
            message_id: envelope.id,
            uid_validity: 42,
            uid,
        };
        rows.push(ImapEnvelopeIngest {
            envelope,
            mapping,
            wire_size: Some(size),
        });
    }
    store
        .commit_sized_imap_envelope_batch(account.id, &state, &rows, true, None)
        .unwrap();
    for row in &rows {
        assert_eq!(
            store.imap_message_wire_size(row.envelope.id).unwrap(),
            row.wire_size
        );
    }
    let intent_count = store.list_pending_notification_intents(100).unwrap().len();
    let before = store.imap_folder_state(account.id, folder.id).unwrap();
    let mut invalid_rows = Vec::new();
    for (uid, size) in [(3, 1_u64 << 32), (4, i64::MAX as u64 + 1)] {
        let envelope = message(account.id, folder.id, "must roll back");
        let mapping = ImapMessageUid {
            account_id: account.id,
            folder_id: folder.id,
            message_id: envelope.id,
            uid_validity: 42,
            uid,
        };
        invalid_rows.push(ImapEnvelopeIngest {
            envelope,
            mapping,
            wire_size: Some(size),
        });
    }
    let next = ImapFolderState {
        uid_next: Some(5),
        cursor_json: "{\"last_uid\":4}".into(),
        ..state
    };
    assert!(
        store
            .commit_sized_imap_envelope_batch(
                account.id,
                &next,
                &invalid_rows,
                true,
                before.as_ref()
            )
            .is_err()
    );
    assert_eq!(
        store.imap_folder_state(account.id, folder.id).unwrap(),
        before
    );
    assert_eq!(
        store
            .imap_uids_by_folder(account.id, folder.id, 42)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        store.list_pending_notification_intents(100).unwrap().len(),
        intent_count
    );
    for row in invalid_rows {
        assert!(store.message_envelope(row.envelope.id).is_err());
    }
}
