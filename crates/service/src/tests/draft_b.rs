use super::*;

#[test]
fn persist_imap_uid_survives_table_loss_and_draft_resave() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store opens");
    let account = Account {
        id: Uuid::new_v4(),
        email: "sender@example.com".to_owned(),
        display_name: "Sender".to_owned(),
        protocol: mailbox_core::ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let drafts_folder = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Drafts".to_owned(),
        path: "Drafts".to_owned(),
        special_use: Some(SpecialUse::Drafts),
        subscribed: true,
        parent_id: None,
    };
    let mut draft = outbound_for_test(&account.email);
    store.insert_account(&account).expect("account inserts");
    store
        .insert_folder(&drafts_folder)
        .expect("drafts folder inserts");
    let first = save_draft_copy_and_queue_sync(&store, &paths, &account, &draft, None, None)
        .expect("first save");
    let mapping = mailbox_core::ImapMessageUid {
        account_id: account.id,
        folder_id: drafts_folder.id,
        message_id: first.draft_message_id,
        uid_validity: 99,
        uid: 42,
    };
    persist_imap_uid_mapping(&store, &mapping, Some(&paths)).expect("persist");
    assert_eq!(
        store
            .imap_uid_by_message_id(first.draft_message_id)
            .expect("table reads")
            .map(|row| row.uid),
        Some(42)
    );
    store
        .delete_imap_message_uid(first.draft_message_id)
        .expect("table mapping dropped");
    assert_eq!(
        draft_snapshot_imap_uid(&store, &paths, first.draft_message_id).expect("snapshot reads"),
        Some((42, 99))
    );
    assert_eq!(
        draft_replace_imap_uid(
            &store,
            &paths,
            account.id,
            drafts_folder.id,
            first.draft_message_id
        )
        .map(|row| (row.uid, row.uid_validity)),
        Some((42, 99))
    );

    draft.subject = "edited again".to_owned();
    let second = save_draft_copy_and_queue_sync(
        &store,
        &paths,
        &account,
        &draft,
        Some(first.draft_message_id),
        None,
    )
    .expect("second save");
    assert_eq!(second.draft_message_id, first.draft_message_id);
    assert_eq!(
        draft_snapshot_imap_uid(&store, &paths, second.draft_message_id).expect("preserved"),
        Some((42, 99))
    );
}

#[test]
fn persist_imap_uid_copy_path_writes_table_only() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store opens");
    let account = account_for_test("imap@example.com");
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let message = message_for_test(account.id, inbox.id, "copy target");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");
    persist_imap_uid_mapping(
        &store,
        &mailbox_core::ImapMessageUid {
            account_id: account.id,
            folder_id: inbox.id,
            message_id: message.id,
            uid_validity: 7,
            uid: 15,
        },
        None,
    )
    .expect("table persist");
    assert_eq!(
        store
            .imap_uid_by_message_id(message.id)
            .expect("table reads")
            .map(|row| (row.uid, row.uid_validity)),
        Some((15, 7))
    );
}

#[test]
fn draft_save_ignores_existing_id_outside_drafts_folder() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store opens");
    let account = Account {
        id: Uuid::new_v4(),
        email: "sender@example.com".to_owned(),
        display_name: "Sender".to_owned(),
        protocol: mailbox_core::ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    let drafts_folder = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Drafts".to_owned(),
        path: "Drafts".to_owned(),
        special_use: Some(SpecialUse::Drafts),
        subscribed: true,
        parent_id: None,
    };
    let inbox_mail = message_for_test(account.id, inbox.id, "not a draft");
    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    store
        .insert_folder(&drafts_folder)
        .expect("drafts folder inserts");
    store
        .insert_message_envelope(&inbox_mail)
        .expect("inbox mail");
    let draft = outbound_for_test(&account.email);

    let receipt =
        save_draft_copy_and_queue_sync(&store, &paths, &account, &draft, Some(inbox_mail.id), None)
            .expect("saves new draft");

    assert_ne!(receipt.draft_message_id, inbox_mail.id);
    assert_eq!(
        store
            .message_envelope(inbox_mail.id)
            .expect("inbox untouched")
            .subject,
        "not a draft"
    );
}

#[test]
fn queue_draft_append_enqueues_for_writable_imap() {
    let (directory, store, account) = draft_queue_fixture();
    let paths = AppPaths::from_config_dir(directory.path());
    let draft = outbound_for_test(&account.email);
    let saved = save_draft_copy_and_queue_sync(&store, &paths, &account, &draft, None, None)
        .expect("save and queue");

    let pending = store
        .list_pending_outbox_operations(10)
        .expect("pending lists");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].kind, OutboxOperationKind::AppendDraft);
    assert_eq!(saved.queued_sync_operation_id, Some(pending[0].id));
}

#[test]
fn queue_draft_append_coalesces_pending_for_same_draft() {
    let (directory, store, account) = draft_queue_fixture();
    let paths = AppPaths::from_config_dir(directory.path());
    let mut draft = outbound_for_test(&account.email);
    let first = save_draft_copy_and_queue_sync(&store, &paths, &account, &draft, None, None)
        .expect("first save");
    draft.subject = "Updated draft".to_owned();
    let second = save_draft_copy_and_queue_sync(
        &store,
        &paths,
        &account,
        &draft,
        Some(first.draft_message_id),
        None,
    )
    .expect("second save");
    assert_eq!(first.draft_message_id, second.draft_message_id);
    let queued_draft = rebuild_outbound_from_draft(&store, &paths, second.draft_message_id)
        .expect("load latest snapshot");
    assert_eq!(queued_draft.subject, "Updated draft");
    assert_eq!(
        store
            .list_pending_outbox_operations(10)
            .expect("pending")
            .len(),
        1
    );
}

#[test]
fn queue_draft_append_skips_read_only_account() {
    let (directory, store, account) = draft_queue_fixture();
    let paths = AppPaths::from_config_dir(directory.path());
    let mut config = AppConfig::default();
    config.account_policies.insert(
        account.email.clone(),
        mailbox_core::AccountPolicy {
            read_only: true,
            allow_self_send_tests: true,
            allow_read_tests: true,
            allow_automated_tests: true,
            allow_write_tests: false,
            temporary: false,
            skip_credentials: false,
            note: Some("test read-only".to_owned()),
        },
    );
    config.save_to_paths(&paths).expect("save read-only policy");
    let draft = outbound_for_test(&account.email);
    let saved = save_draft_copy_and_queue_sync(&store, &paths, &account, &draft, None, None)
        .expect("save local draft");
    assert!(saved.queued_sync_operation_id.is_none());
    assert!(store.list_pending_outbox_operations(10).unwrap().is_empty());
    assert!(store.message_envelope(saved.draft_message_id).is_ok());
}

fn draft_queue_fixture() -> (tempfile::TempDir, MailboxStore, Account) {
    let directory = tempfile::tempdir().expect("temporary app storage");
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = account_for_test("sender@example.com");
    store.insert_account(&account).expect("account inserts");
    let folder = folder_for_test(account.id, "Drafts", SpecialUse::Drafts);
    store.insert_folder(&folder).expect("drafts folder inserts");
    (directory, store, account)
}
