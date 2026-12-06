use super::*;

#[test]
fn shared_body_ref_not_orphaned_until_last_message_deleted() {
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
    store.insert_account(&account).expect("account");
    store.insert_folder(&folder).expect("folder");
    let a = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account.id,
        folder_id: folder.id,
        from: EmailAddress {
            display_name: None,
            address: "a@example.com".to_owned(),
        },
        subject: "A".to_owned(),
        snippet: "a".to_owned(),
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
    let b = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account.id,
        folder_id: folder.id,
        from: EmailAddress {
            display_name: None,
            address: "b@example.com".to_owned(),
        },
        subject: "B".to_owned(),
        snippet: "b".to_owned(),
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
    store.insert_message_envelope(&a).expect("a");
    store.insert_message_envelope(&b).expect("b");
    let shared = "msg/shared/body.eml";
    store.set_message_body_ref(a.id, shared).expect("ref a");
    store.set_message_body_ref(b.id, shared).expect("ref b");

    let orphans = store
        .delete_message_collect_orphaned_blobs(a.id)
        .expect("delete a");
    assert!(
        orphans.is_empty(),
        "shared body must not be orphaned while B still references it"
    );
    let orphans = store
        .delete_message_collect_orphaned_blobs(b.id)
        .expect("delete b");
    assert_eq!(orphans, vec![shared.to_owned()]);
}

#[test]
fn reopen_skips_migrate_when_schema_current() {
    let temp = tempfile::tempdir().expect("temp");
    let db = temp.path().join("t.sqlite");
    let store = MailboxStore::open(&db).expect("first open migrates");
    assert!(store.is_schema_current().expect("current"));
    drop(store);
    let store2 = MailboxStore::open(&db).expect("second open");
    assert!(store2.is_schema_current().expect("still current"));
}

#[test]
#[cfg(feature = "sqlcipher")]
fn open_app_database_opens_existing_plaintext_when_encryption_flag_on() {
    use mailbox_core::{AppConfig, AppPaths};

    let temp = tempfile::tempdir().expect("temp");
    let paths = AppPaths::from_config_dir(temp.path());
    MailboxStore::open(paths.database_file()).expect("plaintext database");
    let mut config = AppConfig::default();
    config.database_encryption.enabled = true;
    config.save_to_paths(&paths).expect("settings save");

    MailboxStore::open_app_database(&paths).expect("plaintext database stays readable");
    MailboxStore::open_app_database_read_only(&paths)
        .expect("plaintext reader does not need a key");
    assert!(MailboxStore::looks_like_plaintext_sqlite(
        paths.database_file()
    ));
}

#[test]
fn reopen_enables_foreign_keys_and_cascades_account_rows() {
    let temp = tempfile::tempdir().expect("temp");
    let db = temp.path().join("t.sqlite");
    let account = account();

    let store = MailboxStore::open(&db).expect("first open migrates");
    store.insert_account(&account).expect("account inserts");
    drop(store);

    let store = MailboxStore::open(&db).expect("second open skips migrate");
    assert!(
        store
            .foreign_keys_enabled()
            .expect("foreign key pragma reads")
    );

    let orphan = Folder {
        id: Uuid::new_v4(),
        account_id: Uuid::new_v4(),
        name: "Orphan".to_owned(),
        path: "Orphan".to_owned(),
        special_use: None,
        subscribed: true,
        parent_id: None,
    };
    assert!(
        store.insert_folder(&orphan).is_err(),
        "folders must reject unknown accounts"
    );

    let folder = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Inbox".to_owned(),
        path: "INBOX".to_owned(),
        special_use: Some(mailbox_core::SpecialUse::Inbox),
        subscribed: true,
        parent_id: None,
    };
    store.insert_folder(&folder).expect("folder inserts");
    store.delete_account(account.id).expect("account deletes");
    assert!(
        store
            .list_folders(account.id)
            .expect("folders list")
            .is_empty(),
        "folders must cascade with account deletion"
    );
}

#[test]
fn encrypts_and_decrypts_message_blobs_with_derived_key() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let key = mailbox_storage::derive_blob_key("test-passphrase");
    let blob_store =
        BlobStore::open_with_key(temp_dir.path(), key).expect("keyed blob store opens");
    let message_id = Uuid::new_v4();
    let blob_ref = blob_store
        .put_message_body(message_id, b"full body bytes")
        .expect("encrypted body writes");
    let on_disk = std::fs::read(blob_store.root().join(&blob_ref)).expect("raw file reads");
    assert!(
        on_disk.starts_with(b"MBX1"),
        "on-disk blob must not be plaintext"
    );
    assert_ne!(on_disk, b"full body bytes");
    assert_eq!(
        blob_store.read(&blob_ref).expect("keyed read decrypts"),
        b"full body bytes"
    );

    let plaintext_store = BlobStore::open(temp_dir.path()).expect("plaintext opener");
    assert!(
        plaintext_store.read(&blob_ref).is_err(),
        "unkeyed store must not return ciphertext as body"
    );

    blob_store
        .migrate_encryption(false)
        .expect("decrypt in place");
    assert_eq!(
        std::fs::read(blob_store.root().join(&blob_ref)).expect("decrypted file"),
        b"full body bytes"
    );
    blob_store
        .migrate_encryption(true)
        .expect("re-encrypt in place");
    assert!(
        std::fs::read(blob_store.root().join(&blob_ref))
            .expect("re-encrypted file")
            .starts_with(b"MBX1")
    );
}

#[test]
fn keyed_blob_store_reads_existing_plaintext_without_rewriting() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let message_id = Uuid::new_v4();
    let plaintext_store = BlobStore::open(temp_dir.path()).expect("plaintext opener");
    let blob_ref = plaintext_store
        .put_message_body(message_id, b"legacy plaintext body")
        .expect("plaintext body writes");
    let on_disk_before = std::fs::read(plaintext_store.root().join(&blob_ref)).expect("raw file");
    assert_eq!(on_disk_before, b"legacy plaintext body");

    let keyed = BlobStore::open_with_key(temp_dir.path(), mailbox_storage::derive_blob_key("k"))
        .expect("keyed opener");
    assert_eq!(
        keyed.read(&blob_ref).expect("plaintext remains readable"),
        b"legacy plaintext body"
    );
    let on_disk_after = std::fs::read(keyed.root().join(&blob_ref)).expect("raw file after read");
    assert_eq!(
        on_disk_after, b"legacy plaintext body",
        "reading must not rewrite leftover plaintext"
    );

    let decrypting =
        BlobStore::open_decrypting(temp_dir.path(), mailbox_storage::derive_blob_key("k"))
            .expect("decrypting opener");
    let new_ref = decrypting
        .put_message_body(Uuid::new_v4(), b"new plaintext while decrypting")
        .expect("decrypting writes stay plaintext");
    assert_eq!(
        std::fs::read(decrypting.root().join(&new_ref)).expect("new file"),
        b"new plaintext while decrypting"
    );
}
