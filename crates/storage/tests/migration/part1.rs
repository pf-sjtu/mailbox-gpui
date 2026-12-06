use super::*;

#[test]
fn migrate_normalizes_legacy_capitalized_special_use_so_unified_inbox_sees_history() {
    // 复现真实库 bug:早期数据把 folders.special_use 存成枚举 Debug 形态(如 `Inbox`),
    // 而统一收件箱查询按稳定小写 `inbox` 过滤,导致历史收件箱邮件聚合不到。
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("mailbox.sqlite");

    let account_id = Uuid::new_v4();
    let folder_id = Uuid::new_v4();
    {
        let store = MailboxStore::open(&db_path).expect("storage opens");
        store
            .insert_account(&Account {
                id: account_id,
                email: "user@example.com".to_owned(),
                display_name: "User".to_owned(),
                protocol: ProtocolKind::ImapSmtp,
                auth_type: AuthType::AppPassword,
                status: AccountStatus::Active,
            })
            .expect("account inserts");
        store
            .insert_folder(&Folder {
                id: folder_id,
                account_id,
                name: "Inbox".to_owned(),
                path: "INBOX".to_owned(),
                special_use: Some(SpecialUse::Inbox),
                subscribed: true,
                parent_id: None,
            })
            .expect("folder inserts");
        store
            .insert_message_envelope(&MessageEnvelope {
                id: Uuid::new_v4(),
                account_id,
                folder_id,
                from: EmailAddress {
                    display_name: Some("Alice".to_owned()),
                    address: "alice@example.com".to_owned(),
                },
                subject: "历史邮件".to_owned(),
                snippet: "should be visible".to_owned(),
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
            })
            .expect("message inserts");
    }

    // 把 special_use 改写成遗留大写形态,模拟旧版本落库。
    {
        let conn = rusqlite::Connection::open(&db_path).expect("raw conn");
        conn.execute("UPDATE folders SET special_use = 'Inbox'", [])
            .expect("legacy capitalize");
    }

    // 重新打开后显式 migrate：热路径在 schema 已最新时跳过 heal。
    let store = MailboxStore::open(&db_path).expect("storage reopens");
    store.migrate().expect("heal capitalized special_use");
    let envelopes = store
        .list_unified_inbox_envelopes(50, 0)
        .expect("unified inbox reads");
    assert_eq!(
        envelopes.len(),
        1,
        "迁移后统一收件箱应能聚合到历史收件箱邮件"
    );
    assert_eq!(envelopes[0].subject, "历史邮件");
}

#[test]
#[ignore = "requires MAILBOX_MIGRATION_SNAPSHOT"]
fn migrates_reliability_baseline_schema_28_copy_without_touching_source() {
    let snapshot = std::env::var("MAILBOX_MIGRATION_SNAPSHOT")
        .expect("MAILBOX_MIGRATION_SNAPSHOT must point to a copied production baseline");
    let source = std::path::Path::new(&snapshot);
    assert!(
        source.exists(),
        "reliability baseline must be present for this regression test"
    );
    let temp = tempfile::tempdir().expect("temp dir");
    let copy = temp.path().join("mailbox.sqlite");
    std::fs::copy(source, &copy).expect("baseline copied");
    let store = MailboxStore::open(&copy).expect("legacy baseline migrates");
    assert_eq!(
        store.schema_version().expect("version reads"),
        SCHEMA_VERSION
    );
    assert!(store.is_schema_current().expect("current checks"));
}

#[test]
fn failed_legacy_migration_rolls_back_schema_version() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("legacy.sqlite");
    let conn = rusqlite::Connection::open(&path).expect("raw database");
    conn.execute_batch(
        "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY);
         INSERT INTO schema_migrations(version) VALUES (28);
         CREATE TABLE folders (id TEXT PRIMARY KEY, special_use TEXT);
         CREATE TRIGGER folders_abort BEFORE UPDATE ON folders BEGIN SELECT RAISE(ABORT, 'injected migration failure'); END;",
    ).expect("legacy fixture");
    drop(conn);
    assert!(
        MailboxStore::open(&path).is_err(),
        "injected failure must abort migrate"
    );
    let conn = rusqlite::Connection::open(&path).expect("raw reopen");
    let version: u32 = conn
        .query_row("SELECT MAX(version) FROM schema_migrations", [], |row| {
            row.get(0)
        })
        .expect("version reads");
    assert_eq!(version, 28, "failed migration must not persist schema 33");
}

#[test]
fn migrate_heals_utf7_folder_names_and_backfills_special_use() {
    // 复现真实库残留:UTF-7 解码与命名启发式上线前同步的文件夹,
    // name 仍是 `&XfJT0ZAB-` 线协议形态、special_use 为 NULL
    // (如 [Gmail]/All Mail)。账户凭据失效时无法重同步,必须 migrate 自愈。
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("mailbox.sqlite");

    let account_id = Uuid::new_v4();
    let utf7_folder_id = Uuid::new_v4();
    let all_mail_folder_id = Uuid::new_v4();
    {
        let store = MailboxStore::open(&db_path).expect("storage opens");
        store
            .insert_account(&Account {
                id: account_id,
                email: "user@example.com".to_owned(),
                display_name: "User".to_owned(),
                protocol: ProtocolKind::ImapSmtp,
                auth_type: AuthType::AppPassword,
                status: AccountStatus::NeedsAuth,
            })
            .expect("account inserts");
        // UTF-7 名 + 无 special_use(解码后「已发送」应回填 sent)。
        store
            .insert_folder(&Folder {
                id: utf7_folder_id,
                account_id,
                name: "&XfJT0ZAB-".to_owned(),
                path: "&XfJT0ZAB-".to_owned(),
                special_use: None,
                subscribed: true,
                parent_id: None,
            })
            .expect("utf7 folder inserts");
        // ASCII 名 + 无 special_use(命名启发式应回填 archive)。
        store
            .insert_folder(&Folder {
                id: all_mail_folder_id,
                account_id,
                name: "[Gmail]/All Mail".to_owned(),
                path: "[Gmail]/All Mail".to_owned(),
                special_use: None,
                subscribed: true,
                parent_id: None,
            })
            .expect("all mail folder inserts");
    }

    // 重新打开后显式 migrate：热路径在 schema 已最新时跳过 heal。
    let store = MailboxStore::open(&db_path).expect("storage reopens");
    store.migrate().expect("heal utf-7 folder names");
    let folders = store.list_folders(account_id).expect("folders list");
    let utf7 = folders
        .iter()
        .find(|folder| folder.id == utf7_folder_id)
        .expect("utf7 folder exists");
    assert_eq!(utf7.name, "已发送", "UTF-7 名应解码为可读中文");
    assert_eq!(utf7.path, "&XfJT0ZAB-", "path 保留线协议原始形态");
    assert_eq!(utf7.special_use, Some(SpecialUse::Sent));

    let all_mail = folders
        .iter()
        .find(|folder| folder.id == all_mail_folder_id)
        .expect("all mail folder exists");
    assert_eq!(all_mail.special_use, Some(SpecialUse::Archive));
}

#[test]
fn migrate_repairs_legacy_messages_table_missing_late_columns() {
    // 复现真实库崩溃:旧 messages 表缺 thread_id/pinned/date_epoch,
    // 若依赖这些列的索引放在 SCHEMA_SQL 里,execute_batch 会在建索引时
    // 报 "no such column",导致 migrate 整体失败、所有命令连不上数据库。
    let dir = tempfile::tempdir().expect("tempdir");
    let db = dir.path().join("legacy.sqlite");
    {
        let conn = rusqlite::Connection::open(&db).expect("raw conn");
        conn.execute_batch(
            "CREATE TABLE messages (
                id TEXT PRIMARY KEY,
                account_id TEXT NOT NULL,
                folder_id TEXT NOT NULL,
                from_display_name TEXT,
                from_address TEXT NOT NULL,
                subject TEXT NOT NULL,
                snippet TEXT NOT NULL,
                seen INTEGER NOT NULL DEFAULT 0,
                flagged INTEGER NOT NULL DEFAULT 0,
                has_attachment INTEGER NOT NULL DEFAULT 0,
                body_ref TEXT,
                created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
            );",
        )
        .expect("legacy messages table");
    }

    // 打开应触发 migrate 自愈(补列 + 之后建索引),而不是报错。
    let store = MailboxStore::open(&db).expect("migrate 应修复旧 schema 而非失败");
    let envelopes = store
        .list_unified_inbox_envelopes(10, 0)
        .expect("统一收件箱查询应可执行");
    assert!(envelopes.is_empty());
}

#[test]
fn migration_creates_account_table_and_inserts_metadata_without_credentials() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };

    store
        .insert_account(&account)
        .expect("account metadata inserts");
}

#[test]
fn inserts_prepared_account_with_server_config_and_default_identity() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::NeedsAuth,
    };
    let server_config = AccountServerConfig {
        account_id: account.id,
        source: "builtin_provider".to_owned(),
        domain: "example.com".to_owned(),
        incoming: MailServerPreset {
            host: "imap.example.com".to_owned(),
            port: 993,
            security: SocketSecurity::Ssl,
        },
        outgoing: MailServerPreset {
            host: "smtp.example.com".to_owned(),
            port: 587,
            security: SocketSecurity::Starttls,
        },
        auth_hint: "app_password".to_owned(),
        incoming_username: Some(r"example\reader".to_owned()),
        outgoing_username: Some(r"example\sender".to_owned()),
    };

    let identity = Identity {
        id: Uuid::new_v4(),
        account_id: account.id,
        display_name: account.display_name.clone(),
        reply_to: None,
        signature_id: None,
        is_default: true,
    };
    store
        .insert_prepared_account(&account, &server_config, &identity)
        .expect("prepared account inserts atomically");

    let loaded = store
        .account_server_config(account.id)
        .expect("server config reads")
        .expect("server config exists");

    assert_eq!(loaded, server_config);
    assert_eq!(
        store.list_identities(account.id).unwrap(),
        vec![identity.clone()]
    );
    assert_eq!(
        store.account_by_id(account.id).unwrap(),
        Some(account.clone())
    );
    assert!(
        store
            .insert_prepared_account(&account, &server_config, &identity)
            .unwrap_err()
            .to_string()
            .contains("ACCOUNT_EMAIL_EXISTS")
    );
}

#[test]
fn updates_account_status_after_validation() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::NeedsAuth,
    };

    store.insert_account(&account).expect("account inserts");
    store
        .update_account_status(account.id, AccountStatus::Active)
        .expect("account status updates");

    assert_eq!(
        store.account_status(account.id).expect("status reads"),
        AccountStatus::Active
    );

    for status in [
        AccountStatus::Disabled,
        AccountStatus::NeedsAuth,
        AccountStatus::Error,
        AccountStatus::PendingCleanup,
    ] {
        store
            .update_account_status(account.id, status)
            .expect("account status updates");
        assert_eq!(
            store.account_status(account.id).expect("status reads"),
            status
        );
    }
}

#[test]
fn lists_accounts_and_updates_profile() {
    let store = MailboxStore::open(":memory:").expect("storage opens");
    let account = Account {
        id: Uuid::new_v4(),
        email: "user@example.com".to_owned(),
        display_name: "User".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
    };

    store.insert_account(&account).expect("account inserts");
    store
        .update_account_profile(account.id, "Renamed", AuthType::OAuth2)
        .expect("profile updates");

    let accounts = store.list_accounts().expect("accounts list");
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].display_name, "Renamed");
    assert_eq!(accounts[0].auth_type, AuthType::OAuth2);
}
