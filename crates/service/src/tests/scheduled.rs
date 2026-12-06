use super::*;

#[test]
fn draft_save_allows_empty_recipients() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store opens");
    let account = Account {
        id: Uuid::new_v4(),
        email: "sender@example.com".to_owned(),
        display_name: "Sender".to_owned(),
        protocol: mailbox_core::ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::NeedsAuth,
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
    draft.to.clear();

    store.insert_account(&account).expect("account inserts");
    store
        .insert_folder(&drafts_folder)
        .expect("drafts folder inserts");

    let receipt = save_draft_copy_and_queue_sync(&store, &paths, &account, &draft, None, None)
        .expect("draft without recipients saves");

    assert!(receipt.queued_sync_operation_id.is_some());
    assert!(
        store
            .message_body_ref(receipt.draft_message_id)
            .expect("body ref reads")
            .is_some()
    );
}

#[test]
fn scheduled_send_saves_draft_and_queues_future_send() {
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

    let receipt = schedule_draft_send(&store, &paths, &account, &draft, 200, 100, None, None)
        .expect("schedules");

    let due = store
        .list_due_scheduled_sends(200, 10)
        .expect("due schedules list");
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].id, receipt.scheduled_send_id);
    assert_eq!(due[0].draft_message_id, receipt.draft_message_id);
}

#[test]
fn scheduled_send_rejects_past_time() {
    let store = MailboxStore::open(":memory:").expect("store opens");
    let account = Account {
        id: Uuid::new_v4(),
        email: "sender@example.com".to_owned(),
        display_name: "Sender".to_owned(),
        protocol: mailbox_core::ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let draft = outbound_for_test(&account.email);
    let paths = AppPaths::from_config_dir("tmp/nonexistent-schedule-test");

    assert!(matches!(
        schedule_draft_send(&store, &paths, &account, &draft, 99, 100, None, None),
        Err(AppError::Validation { code, .. }) if code == "SCHEDULED_SEND_IN_PAST"
    ));
}

#[test]
fn scheduled_send_rebuild_round_trips_snapshot_and_attachments() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store opens");
    let account = account_for_test("sender@example.com");
    let drafts_folder = folder_for_test(account.id, "Drafts", SpecialUse::Drafts);
    let mut draft = outbound_for_test(&account.email);
    draft.attachments.push(OutboundAttachment {
        filename: "report.txt".to_owned(),
        mime_type: "text/plain".to_owned(),
        content: b"quarterly report".to_vec(),
    });

    store.insert_account(&account).expect("account inserts");
    store
        .insert_folder(&drafts_folder)
        .expect("drafts folder inserts");
    let receipt = save_draft_copy_and_queue_sync(&store, &paths, &account, &draft, None, None)
        .expect("draft saves");

    let rebuilt =
        rebuild_outbound_from_draft(&store, &paths, receipt.draft_message_id).expect("rebuilds");
    assert_eq!(rebuilt, draft);
}

#[test]
fn scheduled_send_dispatches_due_task_once() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store opens");
    let account = account_for_test("sender@example.com");
    let drafts_folder = folder_for_test(account.id, "Drafts", SpecialUse::Drafts);
    let draft = outbound_for_test(&account.email);

    store.insert_account(&account).expect("account inserts");
    store
        .insert_folder(&drafts_folder)
        .expect("drafts folder inserts");
    let receipt = schedule_draft_send(&store, &paths, &account, &draft, 200, 100, None, None)
        .expect("schedules");
    let calls = Cell::new(0);

    let sent = dispatch_due_scheduled_sends(
        &store,
        &paths,
        &AppConfig::default(),
        200,
        |_account, _draft, _message_id| {
            calls.set(calls.get() + 1);
            Ok("message-id".to_owned())
        },
    )
    .expect("dispatches");

    assert_eq!(sent, 1);
    assert_eq!(calls.get(), 1);
    assert!(
        store
            .list_due_scheduled_sends(200, 10)
            .expect("due schedules list")
            .iter()
            .all(|scheduled| scheduled.id != receipt.scheduled_send_id)
    );
}

#[test]
fn scheduled_send_success_discards_draft_copy() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store opens");
    let account = account_for_test("sender@example.com");
    let drafts_folder = folder_for_test(account.id, "Drafts", SpecialUse::Drafts);
    let draft = outbound_for_test(&account.email);

    store.insert_account(&account).expect("account inserts");
    store
        .insert_folder(&drafts_folder)
        .expect("drafts folder inserts");
    store
        .insert_folder(&folder_for_test(account.id, "Sent", SpecialUse::Sent))
        .expect("sent folder inserts");
    let receipt = schedule_draft_send(&store, &paths, &account, &draft, 200, 100, None, None)
        .expect("schedules");

    let sent = dispatch_due_scheduled_sends(
        &store,
        &paths,
        &AppConfig::default(),
        200,
        |_account, _draft, _message_id| Ok("message-id".to_owned()),
    )
    .expect("dispatches");

    assert_eq!(sent, 1);
    // 与直发一致：成功后 Drafts 草稿副本被丢弃，不留「草稿 + 已发送」并存。
    assert!(
        store.message_envelope(receipt.draft_message_id).is_err(),
        "发送成功后草稿应已丢弃"
    );
}

#[test]
fn scheduled_send_dispatch_skips_future_task() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store opens");
    let account = account_for_test("sender@example.com");
    let drafts_folder = folder_for_test(account.id, "Drafts", SpecialUse::Drafts);
    let draft = outbound_for_test(&account.email);

    store.insert_account(&account).expect("account inserts");
    store
        .insert_folder(&drafts_folder)
        .expect("drafts folder inserts");
    let receipt = schedule_draft_send(&store, &paths, &account, &draft, 200, 100, None, None)
        .expect("schedules");
    let calls = Cell::new(0);

    let sent = dispatch_due_scheduled_sends(
        &store,
        &paths,
        &AppConfig::default(),
        199,
        |_account, _draft, _message_id| {
            calls.set(calls.get() + 1);
            Ok("message-id".to_owned())
        },
    )
    .expect("dispatches");

    assert_eq!(sent, 0);
    assert_eq!(calls.get(), 0);
    assert_eq!(
        store
            .list_due_scheduled_sends(199, 10)
            .expect("due schedules list"),
        Vec::new()
    );
    let due = store
        .list_due_scheduled_sends(200, 10)
        .expect("due schedules list");
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].id, receipt.scheduled_send_id);
}

#[test]
fn scheduled_send_dispatch_marks_read_only_external_task_failed() {
    let temp_dir = tempfile::tempdir().expect("temp dir creates");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store opens");
    let account = account_for_test("readonly@example.com");
    let drafts_folder = folder_for_test(account.id, "Drafts", SpecialUse::Drafts);
    let mut draft = outbound_for_test(&account.email);
    draft.to = vec![EmailAddress {
        display_name: None,
        address: "external@example.com".to_owned(),
    }];

    store.insert_account(&account).expect("account inserts");
    store
        .insert_folder(&drafts_folder)
        .expect("drafts folder inserts");
    let receipt = schedule_draft_send(&store, &paths, &account, &draft, 200, 100, None, None)
        .expect("schedules");
    let mut config = AppConfig::default();
    config.account_policies.insert(
        account.email.clone(),
        mailbox_core::AccountPolicy {
            read_only: true,
            allow_self_send_tests: false,
            allow_read_tests: true,
            allow_automated_tests: false,
            allow_write_tests: false,
            temporary: false,
            skip_credentials: false,
            note: None,
        },
    );
    let calls = Cell::new(0);

    let sent = dispatch_due_scheduled_sends(
        &store,
        &paths,
        &config,
        200,
        |_account, _draft, _message_id| {
            calls.set(calls.get() + 1);
            Ok("message-id".to_owned())
        },
    )
    .expect("dispatches");

    assert_eq!(sent, 0);
    assert_eq!(calls.get(), 0);
    assert!(
        store
            .list_due_scheduled_sends(200, 10)
            .expect("due schedules list")
            .iter()
            .all(|scheduled| scheduled.id != receipt.scheduled_send_id)
    );
}

#[test]
fn scheduled_send_dispatch_marks_smtp_failure_as_failed() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store opens");
    let account = account_for_test("sender@example.com");
    let drafts_folder = folder_for_test(account.id, "Drafts", SpecialUse::Drafts);
    let draft = outbound_for_test(&account.email);

    store.insert_account(&account).expect("account inserts");
    store
        .insert_folder(&drafts_folder)
        .expect("drafts folder inserts");
    let receipt = schedule_draft_send(&store, &paths, &account, &draft, 200, 100, None, None)
        .expect("schedules");

    let sent = dispatch_due_scheduled_sends(
        &store,
        &paths,
        &AppConfig::default(),
        200,
        |_account, _draft, _message_id| Err("smtp unavailable".to_owned()),
    )
    .expect("dispatches");

    assert_eq!(sent, 0);
    assert!(
        store
            .list_due_scheduled_sends(200, 10)
            .expect("due schedules list")
            .iter()
            .all(|scheduled| scheduled.id != receipt.scheduled_send_id)
    );
}

#[test]
fn scheduled_send_claim_prevents_duplicate_dispatch() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store opens");
    let account = account_for_test("sender@example.com");
    let drafts_folder = folder_for_test(account.id, "Drafts", SpecialUse::Drafts);
    let draft = outbound_for_test(&account.email);

    store.insert_account(&account).expect("account inserts");
    store
        .insert_folder(&drafts_folder)
        .expect("drafts folder inserts");
    let receipt = schedule_draft_send(&store, &paths, &account, &draft, 200, 100, None, None)
        .expect("schedules");
    assert!(
        store
            .claim_scheduled_send(receipt.scheduled_send_id)
            .expect("claim")
    );

    let calls = Cell::new(0);
    let sent = dispatch_due_scheduled_sends(
        &store,
        &paths,
        &AppConfig::default(),
        200,
        |_account, _draft, _message_id| {
            calls.set(calls.get() + 1);
            Ok("should-not-send".to_owned())
        },
    )
    .expect("dispatches");

    assert_eq!(sent, 0);
    assert_eq!(calls.get(), 0);
    assert!(
        store
            .list_due_scheduled_sends(200, 10)
            .expect("due schedules list")
            .is_empty()
    );
}

#[test]
fn scheduled_send_preflight_blocks_oversized_attachment_and_keeps_draft() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store opens");
    let account = account_for_test("sender@example.com");
    let drafts_folder = folder_for_test(account.id, "Drafts", SpecialUse::Drafts);
    let mut draft = outbound_for_test(&account.email);
    // 超过 25MB 直发硬上限：排程时合法，执行点政策校验必须拦截。
    draft.attachments.push(OutboundAttachment {
        filename: "huge.bin".to_owned(),
        mime_type: "application/octet-stream".to_owned(),
        content: vec![0u8; 26_000_000],
    });

    store.insert_account(&account).expect("account inserts");
    store
        .insert_folder(&drafts_folder)
        .expect("drafts folder inserts");
    let receipt = schedule_draft_send(&store, &paths, &account, &draft, 200, 100, None, None)
        .expect("schedules");
    let calls = Cell::new(0);

    let sent = dispatch_due_scheduled_sends(
        &store,
        &paths,
        &AppConfig::default(),
        200,
        |_account, _draft, _message_id| {
            calls.set(calls.get() + 1);
            Ok("should-not-send".to_owned())
        },
    )
    .expect("dispatches");

    assert_eq!(sent, 0);
    assert_eq!(calls.get(), 0, "preflight 拦截后发送替身不得被调用");
    let record = store
        .scheduled_send(receipt.scheduled_send_id)
        .expect("scheduled read");
    assert_eq!(record.status, ScheduledSendStatus::Failed);
    let last_error = record.last_error.clone().expect("last_error persisted");
    assert!(last_error.contains("preflight"), "{last_error}");
    // 草稿保留：失败后仍可重建快照，用户可修改后重新排程。
    rebuild_outbound_from_draft(&store, &paths, receipt.draft_message_id).expect("draft survives");
    // 不自动重发未知结果：失败终态不再出现在 due 列表。
    let calls2 = Cell::new(0);
    let sent2 = dispatch_due_scheduled_sends(
        &store,
        &paths,
        &AppConfig::default(),
        300,
        |_account, _draft, _message_id| {
            calls2.set(calls2.get() + 1);
            Ok("should-not-send".to_owned())
        },
    )
    .expect("second dispatch");
    assert_eq!((sent2, calls2.get()), (0, 0));
}

#[test]
fn scheduled_send_preflight_blocks_deactivated_account() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let paths = AppPaths::from_config_dir(temp_dir.path());
    let store = MailboxStore::open_app_database(&paths).expect("store opens");
    let account = account_for_test("sender@example.com");
    let drafts_folder = folder_for_test(account.id, "Drafts", SpecialUse::Drafts);
    let draft = outbound_for_test(&account.email);

    store.insert_account(&account).expect("account inserts");
    store
        .insert_folder(&drafts_folder)
        .expect("drafts folder inserts");
    let receipt = schedule_draft_send(&store, &paths, &account, &draft, 200, 100, None, None)
        .expect("schedules");
    // 排程后账户被停用（凭据失效/NeedsAuth）：执行点重新评估状态。
    store
        .update_account_status(account.id, AccountStatus::NeedsAuth)
        .expect("status update");
    let calls = Cell::new(0);

    let sent = dispatch_due_scheduled_sends(
        &store,
        &paths,
        &AppConfig::default(),
        200,
        |_account, _draft, _message_id| {
            calls.set(calls.get() + 1);
            Ok("should-not-send".to_owned())
        },
    )
    .expect("dispatches");

    assert_eq!(sent, 0);
    assert_eq!(calls.get(), 0);
    let record = store
        .scheduled_send(receipt.scheduled_send_id)
        .expect("scheduled read");
    assert_eq!(record.status, ScheduledSendStatus::Failed);
    assert!(record.last_error.is_some(), "失败原因须持久化");
}
