use super::{message, seed_account_folder_message};
use mailbox_core::{
    AppError, Folder, ImapFolderState, ImapMessageUid, OutboxOperation, OutboxOperationKind,
    OutboxOperationStatus, SpecialUse,
};
use mailbox_storage::{ImapEnvelopeIngest, ImapLocalArchive, MailboxStore};
use uuid::Uuid;

fn epoch(store: &MailboxStore, folder: &Folder, value: u64) {
    store
        .upsert_imap_folder_state(
            folder.account_id,
            &ImapFolderState {
                folder_id: folder.id,
                uid_validity: Some(value),
                uid_next: Some(80),
                highest_modseq: None,
                cursor_json: "{}".into(),
                error_json: None,
            },
        )
        .unwrap();
}

fn folder(store: &MailboxStore, reference: &Folder, path: &str, special: SpecialUse) -> Folder {
    let folder = Folder {
        id: Uuid::new_v4(),
        path: path.into(),
        name: path.into(),
        special_use: Some(special),
        ..reference.clone()
    };
    store.insert_folder(&folder).unwrap();
    folder
}

fn mapped(store: &MailboxStore, folder: &Folder, message: Uuid, uid_validity: u64) {
    store
        .upsert_imap_message_uid(&ImapMessageUid {
            account_id: folder.account_id,
            folder_id: folder.id,
            message_id: message,
            uid_validity,
            uid: 9,
        })
        .unwrap();
}

#[test]
fn archive_uses_mapped_remote_folder_and_can_keep_missing_body_reference() {
    let store = MailboxStore::open(":memory:").unwrap();
    let (account, inbox, message) = seed_account_folder_message(&store);
    let archive = folder(&store, &inbox, "Archive", SpecialUse::Archive);
    epoch(&store, &inbox, 11);
    epoch(&store, &archive, 29);
    mapped(&store, &inbox, message.id, 11);
    store
        .move_message_to_folder(message.id, archive.id)
        .unwrap();
    assert!(store.imap_local_archive(message.id).unwrap().is_none());
    epoch(&store, &inbox, 12);
    store
        .set_message_body_ref_partial(message.id, "fixture/missing.eml", true)
        .unwrap();
    assert_eq!(
        store.imap_local_archive(message.id).unwrap(),
        Some(ImapLocalArchive {
            message_id: message.id,
            account_id: account.id,
            folder_id: archive.id,
            folder_path: "Archive".into(),
            uid_validity: Some(29),
            rfc_message_id: None,
            body_ref: Some("fixture/missing.eml".into()),
            body_partial: true,
        })
    );
}

#[test]
fn archive_excludes_queued_append_and_local_sent_but_keeps_detached_sent() {
    let store = MailboxStore::open(":memory:").unwrap();
    let (account, inbox, append) = seed_account_folder_message(&store);
    store
        .enqueue_outbox_operation(&OutboxOperation {
            id: Uuid::new_v4(),
            account_id: account.id,
            kind: OutboxOperationKind::AppendDraft,
            payload_json: serde_json::json!({"message_id": append.id}).to_string(),
            status: OutboxOperationStatus::Pending,
            retry_count: 0,
            last_error_json: None,
        })
        .unwrap();
    assert!(store.imap_local_archive(append.id).unwrap().is_none());
    let drafts = folder(&store, &inbox, "Drafts", SpecialUse::Drafts);
    let sent = folder(&store, &inbox, "Sent", SpecialUse::Sent);
    let draft = message(account.id, drafts.id, "draft");
    let sent_copy = message(account.id, sent.id, "local sent");
    let detached = message(account.id, sent.id, "detached sent");
    for fixture in [&draft, &sent_copy, &detached] {
        store.insert_message_envelope(fixture).unwrap();
    }
    store
        .begin_compose_attempt(sent_copy.id, account.id, None, "<sent@example.test>")
        .unwrap();
    assert!(store.imap_local_archive(draft.id).unwrap().is_none());
    assert!(store.imap_local_archive(sent_copy.id).unwrap().is_none());
    assert!(store.imap_local_archive(detached.id).unwrap().is_some());
}

#[test]
fn owner_lookup_preserves_namespace_and_rejects_source_drift_without_mutations() {
    let store = MailboxStore::open(":memory:").unwrap();
    let (account, inbox, source) = seed_account_folder_message(&store);
    epoch(&store, &inbox, 31);
    let other = folder(&store, &inbox, "Other", SpecialUse::Archive);
    epoch(&store, &other, 31);
    let unrelated = message(account.id, other.id, "wrong mailbox");
    let target = message(account.id, inbox.id, "remote owner");
    for fixture in [&unrelated, &target] {
        store.insert_message_envelope(fixture).unwrap();
    }
    mapped(&store, &other, unrelated.id, 31);
    mapped(&store, &inbox, target.id, 30);
    let snapshot = store.imap_local_archive(source.id).unwrap().unwrap();
    assert_eq!(store.imap_verified_copy_owner(&snapshot, 9).unwrap(), None);
    mapped(&store, &inbox, target.id, 31);
    store.move_message_to_folder(target.id, other.id).unwrap();
    assert_eq!(
        store.imap_verified_copy_owner(&snapshot, 9).unwrap(),
        Some((target.id, None))
    );
    assert!(store.imap_uid_by_message_id(source.id).unwrap().is_none());
    epoch(&store, &inbox, 32);
    assert!(matches!(
        store.imap_verified_copy_owner(&snapshot, 9),
        Err(AppError::Validation { code, .. }) if code == "IMAP_ARCHIVE_CHANGED"
    ));
}

fn recovered(folder: &Folder) -> ImapEnvelopeIngest {
    let mut envelope = message(folder.account_id, folder.id, "Recovery only token");
    envelope.rfc_message_id = Some("<Case@example.test>".into());
    let mapping = ImapMessageUid {
        account_id: folder.account_id,
        folder_id: folder.id,
        message_id: envelope.id,
        uid_validity: 31,
        uid: 9,
    };
    ImapEnvelopeIngest {
        envelope,
        mapping,
        wire_size: Some(1234),
    }
}

#[test]
fn recovering_archive_is_searchable_and_idempotent_without_rebinding_source() {
    let store = MailboxStore::open(":memory:").unwrap();
    let (account, inbox, source) = seed_account_folder_message(&store);
    epoch(&store, &inbox, 31);
    store
        .set_message_body_ref_partial(source.id, "fixture/archived.html", true)
        .unwrap();
    let original = store.message_envelope(source.id).unwrap();
    let snapshot = store.imap_local_archive(source.id).unwrap().unwrap();
    let cursor = store.imap_folder_state(account.id, inbox.id).unwrap();
    let first = recovered(&inbox);
    let saved = store.commit_imap_archive_copy(&snapshot, &first).unwrap();
    assert_eq!(saved, first.envelope.id);
    assert_eq!(
        store
            .commit_imap_archive_copy(&snapshot, &recovered(&inbox))
            .unwrap(),
        saved
    );
    assert_eq!(store.imap_local_archive(source.id).unwrap(), Some(snapshot));
    assert_eq!(store.message_envelope(source.id).unwrap(), original);
    assert_eq!(
        store.imap_uid_by_message_id(saved).unwrap(),
        Some(first.mapping)
    );
    assert_eq!(store.imap_message_wire_size(saved).unwrap(), Some(1234));
    assert_eq!(store.search_messages("Recovery").unwrap(), vec![saved]);
    assert_eq!(
        store.imap_folder_state(account.id, inbox.id).unwrap(),
        cursor
    );
    assert!(
        store
            .list_pending_notification_intents(10)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn recovering_archive_refuses_stale_source_and_conflicting_uid_owner() {
    let store = MailboxStore::open(":memory:").unwrap();
    let (account, inbox, source) = seed_account_folder_message(&store);
    epoch(&store, &inbox, 31);
    let snapshot = store.imap_local_archive(source.id).unwrap().unwrap();
    let mut owner = message(account.id, inbox.id, "Other identity");
    owner.rfc_message_id = Some("<case@example.test>".into());
    store.insert_message_envelope(&owner).unwrap();
    mapped(&store, &inbox, owner.id, 31);
    let copy = recovered(&inbox);
    assert!(matches!(store.commit_imap_archive_copy(&snapshot, &copy),
        Err(AppError::Validation { code, .. }) if code == "IMAP_ARCHIVE_UID_OWNED"));
    assert!(store.message_envelope(copy.envelope.id).is_err());
    assert_eq!(
        store.imap_verified_copy_owner(&snapshot, 9).unwrap(),
        Some((owner.id, owner.rfc_message_id))
    );
    epoch(&store, &inbox, 32);
    assert!(matches!(store.commit_imap_archive_copy(&snapshot, &copy),
        Err(AppError::Validation { code, .. }) if code == "IMAP_ARCHIVE_CHANGED"));
    assert!(store.search_messages("Recovery").unwrap().is_empty());
}

#[test]
fn recovering_archive_rolls_back_the_new_envelope_if_mapping_fails() {
    let store = MailboxStore::open(":memory:").unwrap();
    let (_, inbox, source) = seed_account_folder_message(&store);
    epoch(&store, &inbox, 31);
    let snapshot = store.imap_local_archive(source.id).unwrap().unwrap();
    let mut copy = recovered(&inbox);
    copy.wire_size = Some(u64::MAX);
    assert!(store.commit_imap_archive_copy(&snapshot, &copy).is_err());
    assert!(store.message_envelope(copy.envelope.id).is_err());
    assert_eq!(store.imap_verified_copy_owner(&snapshot, 9).unwrap(), None);
    assert_eq!(store.imap_local_archive(source.id).unwrap(), Some(snapshot));
    assert!(store.search_messages("Recovery").unwrap().is_empty());
}
