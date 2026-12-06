use super::*;

#[test]
fn body_stamp_requires_an_existing_versioned_unencrypted_file() {
    let directory = tempfile::tempdir().unwrap();
    let blobs = BlobStore::open(directory.path()).unwrap();
    let message = Uuid::new_v4();
    let fixed = blobs.put_message_body(message, b"mutable").unwrap();
    assert!(blobs.versioned_plain_body_stamp(&fixed).unwrap().is_none());

    let (name, writing) = blobs
        .put_prefetched_message_body(message, b"plain")
        .unwrap();
    assert!(blobs.versioned_plain_body_stamp(&name).unwrap().is_some());
    drop(writing);
    blobs.delete_refs(std::slice::from_ref(&name)).unwrap();
    assert!(blobs.versioned_plain_body_stamp(&name).is_err());

    let keyed = BlobStore::open_with_key(directory.path(), [7; 32]).unwrap();
    let (name, _writing) = keyed
        .put_prefetched_message_body(message, b"encrypted")
        .unwrap();
    assert!(keyed.versioned_plain_body_stamp(&name).unwrap().is_none());
    assert_eq!(keyed.read(&name).unwrap(), b"encrypted");
}

#[test]
fn stores_body_blob_outside_message_metadata() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let blob_store = BlobStore::open(temp_dir.path()).expect("blob store opens");
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = account();
    let folder = mailbox_core::Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Inbox".to_owned(),
        path: "INBOX".to_owned(),
        special_use: Some(mailbox_core::SpecialUse::Inbox),
        subscribed: true,
        parent_id: None,
    };
    let message = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account.id,
        folder_id: folder.id,
        from: EmailAddress {
            display_name: None,
            address: "sender@example.com".to_owned(),
        },
        subject: "Blob".to_owned(),
        snippet: "Only metadata".to_owned(),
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

    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&folder).expect("folder inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");

    let body_ref = blob_store
        .put_message_body(message.id, b"full body bytes")
        .expect("body blob writes");
    store
        .set_message_body_ref(message.id, &body_ref)
        .expect("body ref saves");

    assert_eq!(
        blob_store.read(&body_ref).expect("body blob reads"),
        b"full body bytes"
    );
    assert_eq!(
        store.message_body_ref(message.id).expect("body ref reads"),
        Some(body_ref)
    );
}

#[test]
fn stores_attachment_metadata_with_blob_reference() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let blob_store = BlobStore::open(temp_dir.path()).expect("blob store opens");
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = account();
    let folder = mailbox_core::Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Inbox".to_owned(),
        path: "INBOX".to_owned(),
        special_use: Some(mailbox_core::SpecialUse::Inbox),
        subscribed: true,
        parent_id: None,
    };
    let message = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account.id,
        folder_id: folder.id,
        from: EmailAddress {
            display_name: None,
            address: "sender@example.com".to_owned(),
        },
        subject: "Attachment".to_owned(),
        snippet: "Has attachment".to_owned(),
        seen: false,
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

    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&folder).expect("folder inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    let blob_ref = blob_store
        .put_attachment(message.id, "invoice.pdf", b"%PDF-1.7")
        .expect("attachment blob writes");

    store
        .insert_attachment_metadata(
            message.id,
            "invoice.pdf",
            "application/pdf",
            blob_ref.as_str(),
            false,
            None,
            8,
        )
        .expect("attachment metadata inserts");

    assert_eq!(store.attachment_count().expect("count reads"), 1);
    assert_eq!(
        blob_store.read(&blob_ref).expect("attachment blob reads"),
        b"%PDF-1.7"
    );
}

#[test]
fn deletes_account_metadata_and_blob_files() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let blob_store = BlobStore::open(temp_dir.path()).expect("blob store opens");
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = account();
    let folder = mailbox_core::Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Inbox".to_owned(),
        path: "INBOX".to_owned(),
        special_use: Some(mailbox_core::SpecialUse::Inbox),
        subscribed: true,
        parent_id: None,
    };
    let message = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account.id,
        folder_id: folder.id,
        from: EmailAddress {
            display_name: None,
            address: "sender@example.com".to_owned(),
        },
        subject: "Delete".to_owned(),
        snippet: "Cleanup".to_owned(),
        seen: false,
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

    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&folder).expect("folder inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    let body_ref = blob_store
        .put_message_body(message.id, b"body")
        .expect("body writes");
    let attachment_ref = blob_store
        .put_attachment(message.id, "a.txt", b"attachment")
        .expect("attachment writes");
    store
        .set_message_body_ref(message.id, &body_ref)
        .expect("body ref saves");
    store
        .insert_attachment_metadata(
            message.id,
            "a.txt",
            "text/plain",
            &attachment_ref,
            false,
            None,
            10,
        )
        .expect("attachment metadata inserts");

    let blob_refs = store.account_blob_refs(account.id).expect("blob refs list");
    assert_eq!(blob_refs.len(), 2);
    blob_store
        .delete_refs(&blob_refs)
        .expect("blob refs delete");
    store.delete_account(account.id).expect("account deletes");

    assert_eq!(store.account_count().expect("account count reads"), 0);
    assert_eq!(store.message_count().expect("message count reads"), 0);
    assert!(blob_store.read(&body_ref).is_err());
    assert!(blob_store.read(&attachment_ref).is_err());
}

#[test]
fn delete_message_returns_orphaned_blobs_and_files_can_be_removed() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let blob_store = BlobStore::open(temp_dir.path()).expect("blob store opens");
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = account();
    let folder = mailbox_core::Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Inbox".to_owned(),
        path: "INBOX".to_owned(),
        special_use: Some(mailbox_core::SpecialUse::Inbox),
        subscribed: true,
        parent_id: None,
    };
    let message = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account.id,
        folder_id: folder.id,
        from: EmailAddress {
            display_name: None,
            address: "sender@example.com".to_owned(),
        },
        subject: "Cleanup".to_owned(),
        snippet: "body".to_owned(),
        seen: false,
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
    store.insert_account(&account).expect("account");
    store.insert_folder(&folder).expect("folder");
    store.insert_message_envelope(&message).expect("message");
    let body_ref = blob_store
        .put_message_body(message.id, b"body-bytes")
        .expect("body");
    let att_ref = blob_store
        .put_attachment(message.id, "a.txt", b"att")
        .expect("att");
    store
        .set_message_body_ref(message.id, &body_ref)
        .expect("body ref");
    store
        .insert_attachment_metadata(message.id, "a.txt", "text/plain", &att_ref, false, None, 3)
        .expect("meta");

    let orphans = store
        .delete_message_collect_orphaned_blobs(message.id)
        .expect("delete");
    assert_eq!(orphans.len(), 2);
    blob_store.delete_refs(&orphans).expect("delete files");
    assert!(blob_store.read(&body_ref).is_err());
    assert!(blob_store.read(&att_ref).is_err());
}

#[test]
fn explicit_blob_guard_prevents_gc_until_database_reference_is_committed() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let blob_store = BlobStore::open(temp_dir.path()).expect("blob store opens");
    let message_id = Uuid::new_v4();
    let blob_ref = blob_store
        .put_message_body(message_id, b"in flight")
        .expect("write");
    let guard = blob_store.acquire_inflight_guard(&blob_ref).expect("guard");
    blob_store
        .delete_refs(std::slice::from_ref(&blob_ref))
        .expect("guarded gc skips");
    assert_eq!(
        blob_store.read(&blob_ref).expect("still present"),
        b"in flight"
    );
    drop(guard);
    blob_store
        .delete_refs(std::slice::from_ref(&blob_ref))
        .expect("gc deletes after guard");
    assert!(blob_store.read(&blob_ref).is_err());
}

#[test]
fn blob_guards_are_shared_across_store_instances_and_nested_lifetimes() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let writer = BlobStore::open(temp_dir.path()).expect("writer opens");
    let collector = BlobStore::open(temp_dir.path()).expect("collector opens");
    let blob_ref = writer
        .put_message_body(Uuid::new_v4(), b"shared guard")
        .expect("write");
    let outer = writer
        .acquire_inflight_guard(&blob_ref)
        .expect("outer guard");
    let inner = collector
        .acquire_inflight_guard(&blob_ref)
        .expect("inner guard");
    drop(inner);
    collector
        .delete_refs(std::slice::from_ref(&blob_ref))
        .expect("outer guard still blocks gc");
    assert_eq!(
        writer.read(&blob_ref).expect("blob remains"),
        b"shared guard"
    );
    drop(outer);
    collector
        .delete_refs(std::slice::from_ref(&blob_ref))
        .expect("final guard release enables gc");
    assert!(writer.read(&blob_ref).is_err());
}
