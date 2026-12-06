use super::*;

#[test]
fn accepted_outbound_snapshot_repairs_sent_locally_without_a_second_copy() {
    let dir = tempfile::tempdir().expect("temporary app profile");
    let paths = AppPaths::from_config_dir(dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store opens");
    let account = account_for_test("sender@example.test");
    let draft = outbound_for_test(&account.email);
    let attempt = Uuid::new_v4();
    let remote_id = "<accepted-repair@example.test>";
    let config = AppConfig::default();
    store.insert_account(&account).expect("account persists");
    let fingerprint = compose_request_fingerprint(&draft).expect("stable fingerprint");
    assert!(
        reserve_compose_attempt(
            &store,
            &paths,
            &draft,
            account.id,
            None,
            attempt,
            remote_id,
            &fingerprint,
            None,
            false,
        )
        .expect("reserve")
        .is_none()
    );
    settle_compose_attempt(&store, attempt, Ok(remote_id.to_owned())).expect("remote acceptance");
    let receipt = store
        .find_duplicate_compose_attempt(account.id, &fingerprint)
        .expect("receipt lookup")
        .expect("persisted receipt");
    repair_accepted_compose_attempt(&store, &paths, &config, &receipt).expect("Sent still missing");
    let receipt = store
        .find_duplicate_compose_attempt(account.id, &fingerprint)
        .expect("receipt lookup")
        .expect("snapshot retained");
    assert_eq!(
        receipt.last_error.as_deref(),
        Some("COMPOSE_SENT_FOLDER_MISSING")
    );
    let folder = folder_for_test(account.id, "Sent", SpecialUse::Sent);
    store.insert_folder(&folder).expect("Sent available");
    repair_accepted_compose_attempt(&store, &paths, &config, &receipt).expect("recover Sent");
    assert_eq!(
        store
            .sent_copy_by_rfc_id(account.id, folder.id, remote_id)
            .expect("find"),
        Some(attempt)
    );
    let replay = store
        .find_duplicate_compose_attempt(account.id, &fingerprint)
        .expect("receipt lookup")
        .expect("acceptance still retained");
    assert!(replay.snapshot_ref.is_none());
    let (saved_id, error) = finalize_accepted_compose(
        &store, &paths, &config, &account, &draft, None, attempt, remote_id, None, false,
    );
    assert_eq!(saved_id, Some(attempt));
    assert!(error.is_none());
}

#[test]
fn temp_email_persist_message_and_body_blob() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store");
    let blobs = BlobStore::open_app_blobs(&paths).expect("blobs");
    let account = Account {
        id: Uuid::new_v4(),
        email: "pin-msg@example.com".to_owned(),
        display_name: "Pin Msg".to_owned(),
        protocol: ProtocolKind::TempEmail,
        auth_type: AuthType::Password,
        status: AccountStatus::Active,
    };
    store.insert_account(&account).expect("account");
    let (inbox, _sent) = ensure_temp_mail_folders(&store, account.id).expect("folders");
    let temp_address_id = Uuid::new_v4();
    let mail = mailbox_backends::tempmail::TempMailMessage {
        id: 42,
        source: "Alice <alice@svc.com>".to_owned(),
        address: account.email.clone(),
        subject: "验证码 123456".to_owned(),
        raw: "Subject: 验证码 123456\r\n\r\n您的验证码是 123456".to_owned(),
        created_at: "2026-07-09T12:00:00Z".to_owned(),
        server_codes: vec!["123456".to_owned()],
        ai_extracts: Vec::new(),
    };
    let message_id = persist_temp_mail_message(
        &store,
        &blobs,
        account.id,
        inbox.id,
        temp_address_id,
        &mail,
        true,
    )
    .expect("persist");
    let envelope = store.message_envelope(message_id).expect("envelope");
    assert_eq!(envelope.subject, "验证码 123456");
    assert_eq!(envelope.from.address, "alice@svc.com");
    assert!(envelope.pinned);
    assert!(store.message_body_ref(message_id).ok().flatten().is_some());
    // 幂等：重复持久化不报错
    let again = persist_temp_mail_message(
        &store,
        &blobs,
        account.id,
        inbox.id,
        temp_address_id,
        &mail,
        true,
    )
    .expect("persist again");
    assert_eq!(message_id, again);
}

#[test]
fn save_sent_copy_persists_attachment_metadata_and_reuses_message_id() {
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
    let sent_folder = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Sent".to_owned(),
        path: "Sent".to_owned(),
        special_use: Some(SpecialUse::Sent),
        subscribed: true,
        parent_id: None,
    };
    let mut draft = outbound_for_test(&account.email);
    draft.attachments.push(OutboundAttachment {
        filename: "report.txt".to_owned(),
        mime_type: "text/plain".to_owned(),
        content: b"quarterly report".to_vec(),
    });

    store.insert_account(&account).expect("account inserts");
    store.insert_folder(&sent_folder).expect("folder inserts");

    let rfc_message_id = "<sent-copy-test@mailbox.local>";
    let message_id =
        save_sent_copy_if_possible(&store, &paths, &account, &draft, Some(rfc_message_id))
            .expect("sent copy saves")
            .expect("sent folder exists");

    assert_eq!(store.attachment_count().expect("attachment count reads"), 1);
    assert!(
        store
            .message_body_ref(message_id)
            .expect("body ref reads")
            .is_some()
    );
    let body_ref = store
        .message_body_ref(message_id)
        .expect("body ref reads")
        .expect("body ref exists");
    let raw = BlobStore::open_app_blobs(&paths)
        .expect("blobs open")
        .read(&body_ref)
        .expect("raw reads");
    assert!(String::from_utf8_lossy(&raw).contains(rfc_message_id));
}

#[test]
fn draft_save_persists_local_copy_and_queues_append() {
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
    let draft = outbound_for_test(&account.email);

    store.insert_account(&account).expect("account inserts");
    store
        .insert_folder(&drafts_folder)
        .expect("drafts folder inserts");

    let receipt = save_draft_copy_and_queue_sync(&store, &paths, &account, &draft, None, None)
        .expect("draft saves");

    assert_eq!(receipt.draft_message_id.get_version_num(), 4);
    assert_eq!(store.attachment_count().expect("attachment count reads"), 0);
    let pending = store
        .list_pending_outbox_operations(10)
        .expect("pending lists");
    assert!(receipt.queued_sync_operation_id.is_some());
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].kind, OutboxOperationKind::AppendDraft);
}

#[test]
fn discard_draft_after_send_removes_only_the_draft() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store opens");
    let account = account_for_test("sender@example.com");
    let drafts_folder = folder_for_test(account.id, "Drafts", SpecialUse::Drafts);
    let inbox = folder_for_test(account.id, "Inbox", SpecialUse::Inbox);
    store.insert_account(&account).expect("account inserts");
    store
        .insert_folder(&drafts_folder)
        .expect("drafts folder inserts");
    store.insert_folder(&inbox).expect("inbox inserts");
    let inbox_mail = message_for_test(account.id, inbox.id, "keep me");
    store
        .insert_message_envelope(&inbox_mail)
        .expect("inbox mail");
    let receipt = save_draft_copy_and_queue_sync(
        &store,
        &paths,
        &account,
        &outbound_for_test(&account.email),
        None,
        None,
    )
    .expect("draft saves");

    discard_draft_after_send(
        &store,
        &AppConfig::default(),
        account.id,
        receipt.draft_message_id,
    )
    .expect("discards");

    assert!(
        store.message_envelope(receipt.draft_message_id).is_err(),
        "draft should be gone after send"
    );
    assert_eq!(
        store
            .message_envelope(inbox_mail.id)
            .expect("inbox untouched")
            .subject,
        "keep me"
    );
}

#[test]
fn draft_save_reuses_existing_local_draft_instead_of_inserting_another() {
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
    draft.subject = "updated subject".to_owned();
    draft.text_body = "updated body".to_owned();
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
        store
            .list_message_envelopes_by_folder(drafts_folder.id, 20, 0)
            .expect("drafts list")
            .len(),
        1
    );
    assert_eq!(
        store
            .message_envelope(first.draft_message_id)
            .expect("draft reads")
            .subject,
        "updated subject"
    );
}

#[test]
fn compose_reuses_smtp_message_id_across_draft_saves() {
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
    let draft = outbound_for_test(&account.email);
    store.insert_account(&account).expect("account inserts");
    store
        .insert_folder(&drafts_folder)
        .expect("drafts folder inserts");
    let saved = save_draft_copy_and_queue_sync(&store, &paths, &account, &draft, None, None)
        .expect("draft saves");
    let first = rfc822_message_id_for_compose(&store, &paths, Some(saved.draft_message_id));
    let second = rfc822_message_id_for_compose(&store, &paths, Some(saved.draft_message_id));
    assert_eq!(first, second);
    assert!(first.starts_with('<'));
    assert!(first.ends_with("@mailbox.local>"));

    let mut updated = draft;
    updated.subject = "retry send".to_owned();
    save_draft_copy_and_queue_sync(
        &store,
        &paths,
        &account,
        &updated,
        Some(saved.draft_message_id),
        None,
    )
    .expect("resave");
    let after_save = rfc822_message_id_for_compose(&store, &paths, Some(saved.draft_message_id));
    assert_eq!(first, after_save);
}
