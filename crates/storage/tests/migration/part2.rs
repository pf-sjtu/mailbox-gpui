use super::*;

#[test]
fn manages_multiple_identities_with_single_default() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let first = Identity {
        id: Uuid::new_v4(),
        account_id: account.id,
        display_name: "First".to_owned(),
        reply_to: None,
        signature_id: None,
        is_default: true,
    };
    let second = Identity {
        id: Uuid::new_v4(),
        account_id: account.id,
        display_name: "Second".to_owned(),
        reply_to: Some(EmailAddress {
            display_name: None,
            address: "second@example.com".to_owned(),
        }),
        signature_id: None,
        is_default: true,
    };

    store.insert_account(&account).expect("account inserts");
    store
        .upsert_identity(&first)
        .expect("first identity inserts");
    store
        .upsert_identity(&second)
        .expect("second identity inserts");

    let identities = store.list_identities(account.id).expect("identities list");
    assert_eq!(identities.len(), 2);
    assert_eq!(
        identities
            .iter()
            .filter(|identity| identity.is_default)
            .count(),
        1
    );
    assert_eq!(identities[0].id, second.id);

    store
        .delete_identity(second.id)
        .expect("default identity deletes and fallback promotes");
    let identities = store.list_identities(account.id).expect("identities list");
    assert_eq!(identities.len(), 1);
    assert_eq!(identities[0].id, first.id);
    assert!(identities[0].is_default);
    assert!(store.delete_identity(first.id).is_err());
}

#[test]
fn stores_signatures_and_identity_default_signature() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let signature = Signature {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Default".to_owned(),
        text_body: "-- \nUser".to_owned(),
        html_body: Some("<p>--<br>User</p>".to_owned()),
    };
    let identity = Identity {
        id: Uuid::new_v4(),
        account_id: account.id,
        display_name: "User".to_owned(),
        reply_to: None,
        signature_id: Some(signature.id),
        is_default: true,
    };

    store.insert_account(&account).expect("account inserts");
    store
        .upsert_signature(&signature)
        .expect("signature inserts");
    store.upsert_identity(&identity).expect("identity inserts");

    assert_eq!(
        store.list_signatures(account.id).expect("signatures list"),
        vec![signature]
    );
    assert_eq!(
        store.list_identities(account.id).expect("identities list")[0].signature_id,
        identity.signature_id
    );
}

#[test]
fn migration_creates_core_mail_schema_tables() {
    let store = MailboxStore::open(":memory:").expect("storage opens");

    for table in [
        "schema_migrations",
        "accounts",
        "account_server_configs",
        "account_proxy_configs",
        "identities",
        "signatures",
        "mail_templates",
        "folders",
        "messages",
        "message_flags",
        "message_labels",
        "imap_message_uids",
        "sync_states",
        "outbox_operations",
        "scheduled_sends",
        "contacts",
        "contact_emails",
        "contact_phones",
        "contact_groups",
        "contact_group_members",
        "calendar_events",
        "calendar_event_attendees",
        "calendar_reminders",
        "tasks",
        "calendar_sync_states",
        "calendar_sync_operations",
        "calendar_sync_conflicts",
        "mail_notification_deliveries",
        "notification_preferences",
        "do_not_disturb_schedule",
        "crypto_keys",
        "jmap_account_states",
        "jmap_message_ids",
        "folder_local_meta",
        "saved_searches",
        "sender_filters",
        "bayes_meta",
        "bayes_tokens",
        "mail_rules",
        "rule_applied_actions",
        "forward_targets",
        "vacation_replies",
        "temp_addresses",
    ] {
        assert!(
            store.table_exists(table).expect("table lookup succeeds"),
            "{table}"
        );
    }

    assert_eq!(
        store.schema_version().expect("schema version reads"),
        SCHEMA_VERSION
    );
}

#[test]
fn stores_mail_templates() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let template = MailTemplate {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Follow up".to_owned(),
        subject: "Hello {{name}}".to_owned(),
        text_body: "Hi {{name}}".to_owned(),
        html_body: Some("<p>Hi {{name}}</p>".to_owned()),
    };

    store.insert_account(&account).expect("account inserts");
    store
        .upsert_mail_template(&template)
        .expect("template inserts");

    assert_eq!(
        store
            .list_mail_templates(account.id)
            .expect("templates list"),
        vec![template.clone()]
    );
    assert_eq!(
        store.mail_template(template.id).expect("template reads"),
        Some(template)
    );
}

#[test]
fn inserts_identity_folder_and_message_with_foreign_keys() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };
    let identity = Identity {
        id: Uuid::new_v4(),
        account_id: account.id,
        display_name: "User".to_owned(),
        reply_to: Some(EmailAddress {
            display_name: Some("Reply".to_owned()),
            address: "reply@example.com".to_owned(),
        }),
        signature_id: None,
        is_default: true,
    };
    let folder = Folder {
        id: Uuid::new_v4(),
        account_id: account.id,
        name: "Inbox".to_owned(),
        path: "INBOX".to_owned(),
        special_use: Some(SpecialUse::Inbox),
        subscribed: true,
        parent_id: None,
    };
    let message = MessageEnvelope {
        id: Uuid::new_v4(),
        account_id: account.id,
        folder_id: folder.id,
        from: EmailAddress {
            display_name: Some("Alice".to_owned()),
            address: "alice@example.com".to_owned(),
        },
        subject: "Hello".to_owned(),
        snippet: "Hello from sandbox".to_owned(),
        seen: false,
        flagged: true,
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
    store.insert_identity(&identity).expect("identity inserts");
    store.insert_folder(&folder).expect("folder inserts");
    store
        .insert_message_envelope(&message)
        .expect("message inserts");

    assert_eq!(store.account_count().expect("account count reads"), 1);
    assert_eq!(store.message_count().expect("message count reads"), 1);
}

#[test]
fn account_sort_order_drives_list_order() {
    // 侧栏账户重排：sort_order 优先于 created_at/rowid；NULL 视为排末尾。
    let dir = tempfile::tempdir().expect("tempdir");
    let store = MailboxStore::open(dir.path().join("mailbox.sqlite")).expect("storage opens");

    let ids = [Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()];
    for (index, id) in ids.iter().enumerate() {
        store
            .insert_account(&Account {
                id: *id,
                email: format!("user{index}@example.com"),
                display_name: format!("User {index}"),
                protocol: ProtocolKind::ImapSmtp,
                auth_type: AuthType::AppPassword,
                status: AccountStatus::Active,
            })
            .expect("account inserts");
    }

    let listed = |store: &MailboxStore| -> Vec<Uuid> {
        store
            .list_accounts()
            .expect("accounts list")
            .iter()
            .map(|account| account.id)
            .collect()
    };

    assert_eq!(listed(&store), ids.to_vec(), "初始应按插入序");

    store
        .reorder_accounts(&[ids[2], ids[0], ids[1]])
        .expect("reorder persists");
    assert_eq!(
        listed(&store),
        vec![ids[2], ids[0], ids[1]],
        "重排后应按 sort_order 返回"
    );

    // 重排后新插入的账户（sort_order 为 NULL）应排在末尾。
    let id_d = Uuid::new_v4();
    store
        .insert_account(&Account {
            id: id_d,
            email: "user3@example.com".to_owned(),
            display_name: "User 3".to_owned(),
            protocol: ProtocolKind::ImapSmtp,
            auth_type: AuthType::AppPassword,
            status: AccountStatus::Active,
        })
        .expect("account inserts");
    assert_eq!(listed(&store), vec![ids[2], ids[0], ids[1], id_d]);
}

#[test]
fn upgrade_from_v38_adds_scheduled_last_error_and_blob_ref_indexes() {
    // 模拟 v38 旧库：剔除 v39 引入的列与索引、版本号降回 38，重开触发 migrate。
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("mailbox.sqlite");
    {
        let store = MailboxStore::open(&db_path).expect("storage opens");
        assert_eq!(store.schema_version().expect("version"), SCHEMA_VERSION);
    }
    super::legacy_search::rewrite(&db_path, 38);
    {
        let conn = rusqlite::Connection::open(&db_path).expect("raw conn");
        conn.execute_batch(
            "ALTER TABLE scheduled_sends DROP COLUMN last_error;
             DROP INDEX idx_attachments_blob_ref;
             DROP INDEX idx_messages_body_ref;
             DELETE FROM schema_migrations WHERE version >= 39;",
        )
        .expect("downgrade fixture");
    }
    let started = std::time::Instant::now();
    let store = MailboxStore::open(&db_path).expect("reopen migrates v38 -> v39");
    eprintln!("[v39 migration] elapsed={:?}", started.elapsed());
    assert_eq!(store.schema_version().expect("version"), SCHEMA_VERSION);
    {
        let conn = rusqlite::Connection::open(&db_path).expect("raw conn");
        let has_last_error: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM pragma_table_info('scheduled_sends') WHERE name='last_error'",
                [],
                |row| row.get(0),
            )
            .expect("column probe");
        assert_eq!(has_last_error, 1, "v39 必须补 scheduled_sends.last_error");
        for index in ["idx_attachments_blob_ref", "idx_messages_body_ref"] {
            let exists: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name=?1",
                    [index],
                    |row| row.get(0),
                )
                .expect("index probe");
            assert_eq!(exists, 1, "{index} 应被迁移创建且只建一次");
        }
    }
    // 重复打开：schema 已当前,热路径不再跑 migrate（is_schema_current 短路）。
    drop(store);
    let reopened = MailboxStore::open(&db_path).expect("reopen");
    assert!(reopened.is_schema_current().expect("schema current"));
    assert_eq!(reopened.schema_version().expect("version"), SCHEMA_VERSION);
}
