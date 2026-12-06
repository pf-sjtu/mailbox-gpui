//! 同步层真实往返测试:验证 `account_sync_now` 所依赖的 `sync_imap_folder_incremental`
//! 能把真实 IMAP 服务器(`GreenMail`)上的邮件拉取并落进真实 `MailboxStore`、随后可读。
//!
//! 这正是"收不到历史邮件"根因修复的端到端证明(不经 mock):
//! SMTP 真实投递 → IMAP 真实拉取 → `SQLite` 真实落库 → 列表查询命中。
//!
//! 默认 `#[ignore]`,且需 `insecure-tls-sandbox` feature 让 TLS 接受 `GreenMail` 自签证书:
//! ```text
//! java -Dgreenmail.setup.test.all -Dgreenmail.users=test@example.test:test-password \
//!   -jar tmp/greenmail-standalone-2.1.8.jar
//! cargo test -p mailbox-sync --features insecure-tls-sandbox \
//!   --test greenmail_sync_roundtrip -- --ignored --nocapture
//! ```

#[cfg(feature = "insecure-tls-sandbox")]
mod sandbox_helpers {
    use mailbox_core::EmailAddress;

    pub fn env_or(key: &str, default: &str) -> String {
        std::env::var(key)
            .ok()
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| default.to_owned())
    }

    pub fn env_u16(key: &str, default: u16) -> u16 {
        std::env::var(key)
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(default)
    }

    pub fn addr(address: &str) -> EmailAddress {
        EmailAddress {
            display_name: None,
            address: address.to_owned(),
        }
    }

    pub struct SandboxConfig {
        pub host: String,
        pub imaps_port: u16,
        pub smtps_port: u16,
        pub username: String,
        pub password: String,
    }

    pub fn load_config() -> SandboxConfig {
        SandboxConfig {
            host: env_or("MAILBOX_SANDBOX_HOST", "127.0.0.1"),
            imaps_port: env_u16("MAILBOX_SANDBOX_IMAPS_PORT", 3993),
            smtps_port: env_u16("MAILBOX_SANDBOX_SMTPS_PORT", 3465),
            username: env_or("MAILBOX_SANDBOX_USERNAME", "test@example.test"),
            password: env_or("MAILBOX_SANDBOX_PASSWORD", "test-password"),
        }
    }
}

#[cfg(feature = "insecure-tls-sandbox")]
async fn run_roundtrip_test() {
    use mailbox_backends::{
        OutboundMessage,
        imap::{AsyncImapClient, ImapConnectionConfig},
        smtp::{SmtpAuth, SmtpClient, SmtpConnectionConfig},
    };
    use mailbox_core::{
        Account, AccountServerConfig, AccountStatus, AuthType, Folder, MailServerPreset,
        ProtocolKind, SocketSecurity, SpecialUse,
    };
    use mailbox_storage::MailboxStore;
    use mailbox_sync::imap::{ImapAuth, ImapFolderSyncRequest, sync_imap_folder_incremental};
    use std::time::Duration;
    use uuid::Uuid;

    use self::sandbox_helpers::{addr, load_config};

    let config = load_config();
    assert!(
        matches!(config.host.as_str(), "127.0.0.1" | "localhost" | "::1"),
        "本测试仅向本机沙箱投递"
    );
    let timeout = Duration::from_secs(10);
    let subject = format!("sync-roundtrip-{}", Uuid::new_v4());

    let draft = OutboundMessage {
        from: addr(&config.username),
        to: vec![addr(&config.username)],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: subject.clone(),
        text_body: "同步层真实往返:这封邮件应被增量同步落进本地库".to_owned(),
        html_body: None,
        attachments: Vec::new(),
        request_read_receipt: false,
        extra_headers: Vec::new(),
    };

    // 1) 真实 SMTPS 投递。
    let smtp = SmtpClient::new(SmtpConnectionConfig {
        host: config.host.clone(),
        port: config.smtps_port,
        security: SocketSecurity::Ssl,
        timeout,
    });
    let message_id = smtp
        .send_message(
            &SmtpAuth {
                username: &config.username,
                secret: &config.password,
            },
            &draft,
        )
        .expect("SMTP 发送应成功");
    eprintln!("已投递 message-id={message_id} subject={subject}");

    // 2) 真实内存 store,种入账户与 INBOX 文件夹(模拟账户接入后的本地状态)。
    let store = MailboxStore::open(":memory:").expect("store 打开");
    let account = Account {
        id: Uuid::new_v4(),
        email: config.username.clone(),
        display_name: "Sandbox".to_owned(),
        protocol: ProtocolKind::ImapSmtp,
        auth_type: AuthType::AppPassword,
        status: AccountStatus::Active,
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
    store.insert_account(&account).expect("account 落库");
    store.insert_folder(&folder).expect("folder 落库");
    store
        .upsert_account_server_config(&AccountServerConfig {
            account_id: account.id,
            source: "manual".to_owned(),
            domain: "example.test".to_owned(),
            incoming: MailServerPreset {
                host: config.host.clone(),
                port: config.imaps_port,
                security: SocketSecurity::Ssl,
            },
            outgoing: MailServerPreset {
                host: config.host.clone(),
                port: config.smtps_port,
                security: SocketSecurity::Ssl,
            },
            auth_hint: "password".to_owned(),
            incoming_username: None,
            outgoing_username: None,
        })
        .expect("保存沙箱服务器配置");

    // 3) 用与 account_sync_now 同款的真实 AsyncImapClient + sync_imap_folder_incremental,
    //    轮询直到本次投递被拉取落库(投递为异步,增量同步会在后续轮次拾取新 UID)。
    let imap = AsyncImapClient::new(ImapConnectionConfig {
        account_id: account.id,
        host: config.host.clone(),
        port: config.imaps_port,
        security: mailbox_core::SocketSecurity::Ssl,
        timeout,
    });
    let request = ImapFolderSyncRequest {
        account_id: account.id,
        folder: &folder,
        auth: ImapAuth {
            username: &config.username,
            secret: &config.password,
            secret_kind: mailbox_core::ImapAuthKind::Password,
        },
        batch_limit: 50,
        initial_lookback_days: None,
        history_backfill: false,
        blob_dir: None,
        cancelled: None,
    };

    for attempt in 0..15 {
        let report = sync_imap_folder_incremental(&store, &imap, &request)
            .await
            .expect("增量同步应成功");
        let envelopes = store
            .list_message_envelopes_by_folder(folder.id, 50, 0)
            .expect("读取本地信封应成功");
        if let Some(envelope) = envelopes
            .iter()
            .find(|envelope| envelope.subject == subject)
        {
            eprintln!(
                "第 {attempt} 次同步命中:本轮新增 {} 封,库内共 {} 封",
                report.inserted,
                envelopes.len()
            );
            verify_body_cache_refetch(&store, &imap, &request, envelope.id).await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
    panic!("同步后本地库应包含主题 {subject}");
}

#[cfg(feature = "insecure-tls-sandbox")]
async fn verify_body_cache_refetch(
    store: &mailbox_storage::MailboxStore,
    imap: &mailbox_backends::imap::AsyncImapClient,
    request: &mailbox_sync::imap::ImapFolderSyncRequest<'_>,
    message_id: uuid::Uuid,
) {
    let mapping = store.imap_uid_by_message_id(message_id).unwrap().unwrap();
    let fetch = || {
        imap.fetch_message_body(
            request.auth.username,
            request.auth.secret,
            &request.folder.path,
            mapping.uid,
            request.auth.secret_kind,
        )
    };
    let original = fetch().await.expect("通过真实 IMAP 读取正文");
    assert!(!original.is_empty());
    let directory = tempfile::tempdir().unwrap();
    let blobs = mailbox_storage::BlobStore::open(directory.path()).unwrap();
    let body_ref = blobs.put_message_body(message_id, &original).unwrap();
    store.set_message_body_ref(message_id, &body_ref).unwrap();
    store
        .touch_body_cache(message_id, &body_ref, original.len() as u64, 1)
        .unwrap();
    store
        .index_message_content(message_id, "", "", "", "cacheproofmarker", "")
        .unwrap();

    let candidate = store
        .body_cache_candidates(1, 2)
        .unwrap()
        .pop()
        .expect("可重取 IMAP 缓存");
    assert_eq!(candidate.message_id, message_id);
    let orphaned = store.evict_body_cache(&candidate).unwrap();
    assert_eq!(orphaned, [body_ref.clone()]);
    blobs.delete_refs(&orphaned).unwrap();
    assert!(store.message_body_ref(message_id).unwrap().is_none());
    assert!(!blobs.root().join(&body_ref).exists());
    assert_eq!(
        store.search_messages("cacheproofmarker").unwrap(),
        [message_id]
    );

    let current = store.imap_uid_by_message_id(message_id).unwrap().unwrap();
    assert_eq!(current.uid, mapping.uid);
    assert_eq!(current.uid_validity, mapping.uid_validity);
    assert_eq!(fetch().await.expect("逐出后应经 IMAP 重取"), original);
}

#[tokio::test]
#[ignore = "需真实 IMAP/SMTP 沙箱 + --features insecure-tls-sandbox(GreenMail 自签证书)"]
async fn smtp_send_then_sync_persists_into_store_and_evicted_body_is_refetchable() {
    #[cfg(not(feature = "insecure-tls-sandbox"))]
    {
        panic!("GreenMail 自签证书需启用 `--features insecure-tls-sandbox`");
    }

    #[cfg(feature = "insecure-tls-sandbox")]
    {
        run_roundtrip_test().await;
    }
}
