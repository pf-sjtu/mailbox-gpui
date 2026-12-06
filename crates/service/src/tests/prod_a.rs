use super::*;

/// 生产环境：对真实 `~/.config/mailbox/` 账户做 IMAP/EWS 再验证（不打印凭据）。
/// `MAILBOX_PROD_REVALIDATE=1 cargo test -p mailbox-app prod_revalidate_live_accounts -- --ignored --nocapture`
#[tokio::test]
#[ignore = "生产探测 MAILBOX_PROD_REVALIDATE=1"]
async fn prod_revalidate_live_accounts() {
    if std::env::var("MAILBOX_PROD_REVALIDATE").ok().as_deref() != Some("1") {
        eprintln!("跳过：未设置 MAILBOX_PROD_REVALIDATE=1");
        return;
    }
    let paths = AppPaths::default_paths().expect("default paths");
    let accounts = {
        let store = MailboxStore::open_app_database(&paths).expect("store");
        store.list_accounts().expect("accounts")
    };
    assert!(!accounts.is_empty(), "本地没有账户，无法烟测");
    for account in accounts {
        let domain = account
            .email
            .split_once('@')
            .map_or("unknown", |(_, domain)| domain);
        eprintln!(
            "revalidate protocol={:?} domain={domain} prior_status={:?}",
            account.protocol, account.status
        );
        match crate::sync_commands::account_revalidate(
            crate::sync_commands::AccountSyncRequestDto {
                account_id: account.id.to_string(),
                lookback_days: None,
                history_backfill: false,
                folder_id: None,
                folder_ids: None,
            },
        )
        .await
        {
            Ok(dto) => {
                let error = dto.error.as_deref().unwrap_or("-");
                eprintln!(
                    "  -> status={} imap_ok={} error={error}",
                    dto.status, dto.imap_ok
                );
            }
            Err(error) => eprintln!("  -> command error={error}"),
        }
    }
}

/// 生产环境：对一个 Active IMAP 账户 `APPEND` 一封可识别草稿并立刻 `UID EXPUNGE`。
/// `MAILBOX_PROD_APPEND=1 cargo test -p mailbox-app prod_draft_append_roundtrip -- --ignored --nocapture`
#[tokio::test]
#[ignore = "生产探测 MAILBOX_PROD_APPEND=1"]
async fn prod_draft_append_roundtrip() {
    if std::env::var("MAILBOX_PROD_APPEND").ok().as_deref() != Some("1") {
        eprintln!("跳过：未设置 MAILBOX_PROD_APPEND=1");
        return;
    }
    let paths = AppPaths::default_paths().expect("default paths");
    let marker = format!("mailbox-audit-{}", Uuid::new_v4());
    let rfc822 = format!(
        "From: probe@mailbox.local\r\nTo: probe@mailbox.local\r\nSubject: {marker}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nmailbox audit probe, safe to delete\r\n"
    );
    let (domain, mailbox, username, secret, kind, client) = {
        let store = MailboxStore::open_app_database(&paths).expect("store");
        let account = store
            .list_accounts()
            .expect("accounts")
            .into_iter()
            .find(|account| {
                account.protocol == ProtocolKind::ImapSmtp
                    && account.status == AccountStatus::Active
            })
            .expect("需要至少一个 Active ImapSmtp 账户");
        let domain = account
            .email
            .split_once('@')
            .map_or("unknown", |(_, domain)| domain)
            .to_owned();
        let drafts = store
            .list_folders(account.id)
            .expect("folders")
            .into_iter()
            .find(|folder| folder.special_use == Some(SpecialUse::Drafts))
            .expect("账户没有 Drafts 文件夹");
        let server_config = crate::sync_commands::load_or_infer_server_config(&store, &account)
            .expect("server config");
        let credentials =
            crate::sync_commands::resolve_imap_credentials_fresh(account.id, &account)
                .expect("credentials");
        let client = crate::sync_commands::build_imap_client(account.id, &server_config, &store)
            .expect("imap client");
        (
            domain,
            drafts.path,
            crate::sync_commands::login_username(&account, &server_config),
            credentials.secret,
            credentials.secret_kind,
            client,
        )
    };
    eprintln!("append-probe domain={domain} mailbox={mailbox}");
    let outcome = client
        .append_rfc822_message(&username, &secret, &mailbox, rfc822.as_bytes(), None, kind)
        .await
        .expect("APPEND draft");
    let Some(uid) = outcome.new_uid else {
        panic!("APPEND 成功但未能推断 UID，远端可能残留草稿 subject={marker}");
    };
    eprintln!(
        "  -> appended uid={uid} uidvalidity={:?}",
        outcome.uid_validity
    );
    client
        .expunge_uid_message(&username, &secret, &mailbox, uid, kind)
        .await
        .unwrap_or_else(|error| {
            panic!("EXPUNGE 失败，请手动删除草稿 subject={marker}: {error}");
        });
    eprintln!("  -> expunged ok");
}

/// 生产环境：对一个 Active Exchange 账户 `SaveOnly` 草稿并立刻 `HardDelete`。
/// `MAILBOX_PROD_EWS_DRAFT=1 cargo test -p mailbox-app prod_ews_draft_roundtrip -- --ignored --nocapture`
#[tokio::test]
#[ignore = "生产探测 MAILBOX_PROD_EWS_DRAFT=1"]
async fn prod_ews_draft_roundtrip() {
    if std::env::var("MAILBOX_PROD_EWS_DRAFT").ok().as_deref() != Some("1") {
        eprintln!("跳过：未设置 MAILBOX_PROD_EWS_DRAFT=1");
        return;
    }
    let paths = AppPaths::default_paths().expect("default paths");
    let marker = format!("mailbox-audit-{}", Uuid::new_v4());
    let rfc822 = format!(
        "From: probe@mailbox.local\r\nTo: probe@mailbox.local\r\nSubject: {marker}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nmailbox audit probe, safe to delete\r\n"
    );
    let (domain, endpoint, auth, distinguished, remote_folder_id) = {
        let store = MailboxStore::open_app_database(&paths).expect("store");
        let account = store
            .list_accounts()
            .expect("accounts")
            .into_iter()
            .find(|account| {
                account.protocol == ProtocolKind::Exchange
                    && account.status == AccountStatus::Active
            })
            .expect("需要至少一个 Active Exchange 账户");
        let domain = account
            .email
            .split_once('@')
            .map_or("unknown", |(_, domain)| domain)
            .to_owned();
        let drafts = store
            .list_folders(account.id)
            .expect("folders")
            .into_iter()
            .find(|folder| folder.special_use == Some(SpecialUse::Drafts))
            .expect("账户没有 Drafts 文件夹");
        let (endpoint, username) =
            crate::ews_sync::resolve_ews_endpoint_and_user_pub(&store, &account)
                .expect("ews endpoint");
        let auth = crate::ews_sync::ews_auth_for_account(&account, username).expect("ews auth");
        let (distinguished, remote_folder_id) =
            crate::ews_sync::ews_move_target_from_folder_path(&drafts.path).expect("drafts target");
        (domain, endpoint, auth, distinguished, remote_folder_id)
    };
    eprintln!("ews-draft-probe domain={domain}");
    let client = mailbox_backends::EwsClient::with_config(
        mailbox_backends::EwsConnectionConfig::new(endpoint),
    )
    .expect("ews client");
    let item_id = client
        .create_item_save_draft(
            &auth,
            rfc822.as_bytes(),
            distinguished.as_deref(),
            remote_folder_id.as_deref(),
        )
        .await
        .expect("EWS SaveOnly draft");
    eprintln!("  -> created item_id_len={}", item_id.len());
    client
        .delete_item(&auth, &item_id)
        .await
        .unwrap_or_else(|error| {
            panic!("DeleteItem 失败，请手动删除草稿 subject={marker}: {error}");
        });
    eprintln!("  -> deleted ok");
}

/// 生产环境：`APPEND` 到 Drafts，`UID COPY` 到 Junk，再两边 `UID EXPUNGE`。
/// `MAILBOX_PROD_WRITEBACK=1 cargo test -p mailbox-app prod_imap_copy_and_junk_expunge -- --ignored --nocapture`
#[tokio::test]
#[ignore = "生产探测 MAILBOX_PROD_WRITEBACK=1"]
async fn prod_imap_copy_and_junk_expunge() {
    if !prod_writeback_enabled() {
        eprintln!("跳过：未设置 MAILBOX_PROD_WRITEBACK=1");
        return;
    }
    let paths = AppPaths::default_paths().expect("default paths");
    let marker = format!("mailbox-audit-copy-{}", Uuid::new_v4());
    let rfc822 = live_probe_rfc822(&marker);
    let (domain, drafts, junk, username, secret, kind, client) = {
        let store = MailboxStore::open_app_database(&paths).expect("store");
        let account = live_active_account(&store, ProtocolKind::ImapSmtp);
        let domain = live_domain(&account);
        let folders = store.list_folders(account.id).expect("folders");
        let drafts = folders
            .iter()
            .find(|folder| folder.special_use == Some(SpecialUse::Drafts))
            .expect("需要 Drafts")
            .path
            .clone();
        let junk = folders
            .iter()
            .find(|folder| folder.special_use == Some(SpecialUse::Junk))
            .expect("需要 Junk")
            .path
            .clone();
        let (username, secret, kind, client) = live_imap_client(&store, &account);
        (domain, drafts, junk, username, secret, kind, client)
    };
    eprintln!("copy-junk-probe domain={domain} drafts={drafts} junk={junk}");
    let appended = client
        .append_rfc822_message(&username, &secret, &drafts, rfc822.as_bytes(), None, kind)
        .await
        .expect("APPEND drafts");
    let Some(draft_uid) = appended.new_uid else {
        panic!("APPEND 成功但无 UID，远端可能残留 subject={marker}");
    };
    let copied = client
        .copy_uid_message(&username, &secret, &drafts, draft_uid, &junk, kind)
        .await
        .expect("UID COPY to junk");
    let Some(junk_uid) = copied.new_uid else {
        let _ = client
            .expunge_uid_message(&username, &secret, &drafts, draft_uid, kind)
            .await;
        panic!("COPY 成功但无目标 UID，Drafts 已尝试清理 subject={marker}");
    };
    eprintln!("  -> draft_uid={draft_uid} junk_uid={junk_uid}");
    client
        .expunge_uid_message(&username, &secret, &junk, junk_uid, kind)
        .await
        .unwrap_or_else(|error| panic!("Junk EXPUNGE 失败 subject={marker}: {error}"));
    client
        .expunge_uid_message(&username, &secret, &drafts, draft_uid, kind)
        .await
        .unwrap_or_else(|error| panic!("Drafts EXPUNGE 失败 subject={marker}: {error}"));
    eprintln!("  -> copy+junk expunge ok");
}

/// 生产环境：EWS `SaveOnly` 后 `CopyItem` 到垃圾箱，再删除两份。
/// `MAILBOX_PROD_WRITEBACK=1 cargo test -p mailbox-app prod_ews_copy_roundtrip -- --ignored --nocapture`
#[tokio::test]
#[ignore = "生产探测 MAILBOX_PROD_WRITEBACK=1"]
async fn prod_ews_copy_roundtrip() {
    if !prod_writeback_enabled() {
        eprintln!("跳过：未设置 MAILBOX_PROD_WRITEBACK=1");
        return;
    }
    let paths = AppPaths::default_paths().expect("default paths");
    let marker = format!("mailbox-audit-ews-copy-{}", Uuid::new_v4());
    let rfc822 = live_probe_rfc822(&marker);
    let (domain, endpoint, auth, drafts, junk) = {
        let store = MailboxStore::open_app_database(&paths).expect("store");
        let account = live_active_account(&store, ProtocolKind::Exchange);
        let domain = live_domain(&account);
        let folders = store.list_folders(account.id).expect("folders");
        let drafts_path = folders
            .iter()
            .find(|folder| folder.special_use == Some(SpecialUse::Drafts))
            .expect("需要 Drafts")
            .path
            .clone();
        let junk_path = folders
            .iter()
            .find(|folder| folder.special_use == Some(SpecialUse::Junk))
            .map_or_else(|| "junkemail".to_owned(), |folder| folder.path.clone());
        let (endpoint, username) =
            crate::ews_sync::resolve_ews_endpoint_and_user_pub(&store, &account)
                .expect("ews endpoint");
        let auth = crate::ews_sync::ews_auth_for_account(&account, username).expect("ews auth");
        let drafts =
            crate::ews_sync::ews_move_target_from_folder_path(&drafts_path).expect("drafts");
        let junk = crate::ews_sync::ews_move_target_from_folder_path(&junk_path)
            .unwrap_or((Some("junkemail".to_owned()), None));
        (domain, endpoint, auth, drafts, junk)
    };
    eprintln!("ews-copy-probe domain={domain}");
    let client = mailbox_backends::EwsClient::with_config(
        mailbox_backends::EwsConnectionConfig::new(endpoint),
    )
    .expect("ews client");
    let item_id = client
        .create_item_save_draft(
            &auth,
            rfc822.as_bytes(),
            drafts.0.as_deref(),
            drafts.1.as_deref(),
        )
        .await
        .expect("SaveOnly");
    let copied_id = client
        .copy_item(&auth, &item_id, junk.0.as_deref(), junk.1.as_deref())
        .await
        .expect("CopyItem");
    eprintln!(
        "  -> item_len={} copy_len={}",
        item_id.len(),
        copied_id.len()
    );
    if let Err(error) = client.delete_item(&auth, &copied_id).await {
        let _ = client.delete_item(&auth, &item_id).await;
        panic!("删除副本失败 subject={marker}: {error}");
    }
    client
        .delete_item(&auth, &item_id)
        .await
        .unwrap_or_else(|error| panic!("删除原件失败 subject={marker}: {error}"));
    eprintln!("  -> ews copy+delete ok");
}

/// 生产环境：本地探针邮件经规则转发 SMTP 发到本账户，再删掉本地探针。
/// `MAILBOX_PROD_WRITEBACK=1 cargo test -p mailbox-app prod_rule_forward_self -- --ignored --nocapture`
#[tokio::test]
#[ignore = "生产探测 MAILBOX_PROD_WRITEBACK=1"]
async fn prod_rule_forward_self() {
    if !prod_writeback_enabled() {
        eprintln!("跳过：未设置 MAILBOX_PROD_WRITEBACK=1");
        return;
    }
    let paths = AppPaths::default_paths().expect("default paths");
    let marker = format!("mailbox-audit-fwd-{}", Uuid::new_v4());
    let (domain, account_id, message_id, target) = {
        let store = MailboxStore::open_app_database(&paths).expect("store");
        let account = store
            .list_accounts()
            .expect("accounts")
            .into_iter()
            .find(|account| {
                account.protocol == ProtocolKind::ImapSmtp
                    && account.status == AccountStatus::Active
                    && account.auth_type != AuthType::OAuth2
            })
            .or_else(|| {
                store.list_accounts().ok().and_then(|accounts| {
                    accounts.into_iter().find(|account| {
                        account.protocol == ProtocolKind::ImapSmtp
                            && account.status == AccountStatus::Active
                    })
                })
            })
            .expect("需要 Active ImapSmtp");
        let drafts = store
            .list_folders(account.id)
            .expect("folders")
            .into_iter()
            .find(|folder| folder.special_use == Some(SpecialUse::Drafts))
            .expect("需要 Drafts");
        let mut message = message_for_test(account.id, drafts.id, &marker);
        message.from.address = account.email.clone();
        store.insert_message_envelope(&message).expect("insert");
        attach_rfc822_body(&store, &paths, message.id, &live_probe_rfc822(&marker));
        (
            live_domain(&account),
            account.id,
            message.id,
            account.email.clone(),
        )
    };
    eprintln!("forward-probe domain={domain}");
    let result = send_rule_forward(account_id, message_id, &target, None)
        .await
        .expect("forward command");
    {
        let store = MailboxStore::open_app_database(&paths).expect("store");
        let _ = store.delete_message(message_id);
    }
    assert!(result.sent, "转发未真正发送: {}", result.reason);
    eprintln!("  -> smtp forward accepted reason={}", result.reason);
}
