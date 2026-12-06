use super::*;

/// 生产环境：若存在 OAuth Exchange 账户，用 Bearer 做一次 `FindFolder`。
/// `MAILBOX_PROD_WRITEBACK=1 cargo test -p mailbox-app prod_oauth_exchange_bearer -- --ignored --nocapture`
#[tokio::test]
#[ignore = "生产探测 MAILBOX_PROD_WRITEBACK=1"]
async fn prod_oauth_exchange_bearer() {
    if !prod_writeback_enabled() {
        eprintln!("跳过：未设置 MAILBOX_PROD_WRITEBACK=1");
        return;
    }
    let paths = AppPaths::default_paths().expect("default paths");
    let found = {
        let store = MailboxStore::open_app_database(&paths).expect("store");
        store
            .list_accounts()
            .expect("accounts")
            .into_iter()
            .find(|account| {
                account.protocol == ProtocolKind::Exchange
                    && account.auth_type == AuthType::OAuth2
                    && account.status == AccountStatus::Active
            })
    };
    let Some(account) = found else {
        eprintln!("skip: 本地无 Active OAuth Exchange 账户，Bearer 实网路径无法验收");
        return;
    };
    let domain = live_domain(&account);
    let (endpoint, auth) = {
        let store = MailboxStore::open_app_database(&paths).expect("store");
        let (endpoint, username) =
            crate::ews_sync::resolve_ews_endpoint_and_user_pub(&store, &account)
                .expect("ews endpoint");
        let auth = crate::ews_sync::ews_auth_for_account(&account, username).expect("ews auth");
        assert!(
            matches!(auth, mailbox_backends::EwsAuth::Bearer { .. }),
            "OAuth Exchange 应走 Bearer"
        );
        (endpoint, auth)
    };
    eprintln!("ews-bearer-probe domain={domain}");
    let client = mailbox_backends::EwsClient::with_config(
        mailbox_backends::EwsConnectionConfig::new(endpoint),
    )
    .expect("ews client");
    let folders = client.find_folders(&auth).await.expect("FindFolder Bearer");
    assert!(!folders.is_empty(), "Bearer FindFolder 应返回文件夹");
    eprintln!("  -> bearer find_folders={}", folders.len());
}

/// 生产环境：对真实 IMAP/SMTP 账户做 SMTP `AUTH LOGIN`（不发送邮件、不打印凭据）。
/// OAuth 账户（Outlook 等）走 XOAUTH2，本探测会跳过。
/// `MAILBOX_PROD_SMTP_LOGIN=1 cargo test -p mailbox-app prod_smtp_login_live_accounts -- --ignored --nocapture`
#[test]
#[ignore = "生产探测 MAILBOX_PROD_SMTP_LOGIN=1"]
fn prod_smtp_login_live_accounts() {
    if std::env::var("MAILBOX_PROD_SMTP_LOGIN").ok().as_deref() != Some("1") {
        eprintln!("跳过：未设置 MAILBOX_PROD_SMTP_LOGIN=1");
        return;
    }
    let paths = AppPaths::default_paths().expect("default paths");
    let store = MailboxStore::open_app_database(&paths).expect("store");
    let accounts = store.list_accounts().expect("accounts");
    assert!(!accounts.is_empty(), "本地没有账户，无法烟测");
    let mut probed = 0u32;
    let mut failures = Vec::new();
    for account in accounts {
        let domain = account
            .email
            .split_once('@')
            .map_or("unknown", |(_, domain)| domain);
        if !matches!(
            account.protocol,
            ProtocolKind::ImapSmtp | ProtocolKind::Pop3Smtp
        ) {
            eprintln!(
                "smtp-login skip protocol={:?} domain={domain}",
                account.protocol
            );
            continue;
        }
        let Some(server_config) = store
            .account_server_config(account.id)
            .expect("server config")
        else {
            eprintln!("smtp-login skip domain={domain} reason=no-server-config");
            continue;
        };
        let resolved = match resolve_smtp_secret_for_account_with(account.id, Some(&account)) {
            Ok(resolved) => resolved,
            Err(error) => {
                eprintln!("smtp-login fail domain={domain} error={error}");
                failures.push(domain.to_owned());
                continue;
            }
        };
        if resolved.kind == SmtpSecretKind::OAuthAccessToken {
            eprintln!("smtp-login skip domain={domain} reason=oauth-xoauth2");
            continue;
        }
        let auth = smtp_auth_for_account(&account, &server_config, &resolved.secret);
        probed += 1;
        match crate::protocol_probe::validate_smtp_login(
            &server_config.outgoing,
            &auth.username,
            &resolved.secret,
            Duration::from_secs(30),
        ) {
            Ok(()) => eprintln!("smtp-login ok domain={domain}"),
            Err(error) => {
                eprintln!("smtp-login fail domain={domain} error={error}");
                failures.push(domain.to_owned());
            }
        }
    }
    assert!(
        failures.is_empty(),
        "SMTP AUTH LOGIN 失败: {}",
        failures.join(", ")
    );
    assert!(probed > 0, "没有可探测的密码 SMTP 账户");
}

/// 生产环境：对真实 OAuth IMAP/SMTP 账户自发自收一封探测信（不打印 token）。
/// `MAILBOX_PROD_SMTP_XOAUTH2=1 cargo test -p mailbox-app prod_smtp_xoauth2_self_send -- --ignored --nocapture`
#[tokio::test]
#[ignore = "生产探测 MAILBOX_PROD_SMTP_XOAUTH2=1"]
async fn prod_smtp_xoauth2_self_send() {
    if std::env::var("MAILBOX_PROD_SMTP_XOAUTH2").ok().as_deref() != Some("1") {
        eprintln!("跳过：未设置 MAILBOX_PROD_SMTP_XOAUTH2=1");
        return;
    }
    let paths = AppPaths::default_paths().expect("default paths");
    let store = MailboxStore::open_app_database(&paths).expect("store");
    let accounts = store.list_accounts().expect("accounts");
    let Some(account) = accounts.into_iter().find(|account| {
        account.protocol == ProtocolKind::ImapSmtp
            && resolve_smtp_secret_for_account_with(account.id, Some(account))
                .is_ok_and(|resolved| resolved.kind == SmtpSecretKind::OAuthAccessToken)
    }) else {
        panic!("没有可探测的 OAuth SMTP 账户");
    };
    let domain = account
        .email
        .split_once('@')
        .map_or("unknown", |(_, domain)| domain);
    let stamp = SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let self_addr = EmailAddress {
        display_name: None,
        address: account.email.clone(),
    };
    let draft = OutboundMessage {
        from: self_addr.clone(),
        to: vec![self_addr],
        cc: vec![],
        bcc: vec![],
        subject: format!("mailbox-xoauth2-probe-{stamp}"),
        text_body: "mailbox smtp xoauth2 probe".to_owned(),
        html_body: None,
        attachments: vec![],
        request_read_receipt: false,
        extra_headers: vec![],
    };
    match smtp_send_for_account(account.id, draft).await {
        Ok(message_id) => {
            eprintln!(
                "smtp-xoauth2 send ok domain={domain} message_id_len={}",
                message_id.len()
            );
        }
        Err(error) => panic!("smtp-xoauth2 send fail domain={domain} error={error}"),
    }
}

/// 生产环境：对真实 Exchange/EWS 账户自发自收探测。
/// `MAILBOX_PROD_EWS_SEND=1 cargo test -p mailbox-app prod_ews_send -- --ignored --nocapture`
#[tokio::test]
#[ignore = "生产探测 MAILBOX_PROD_EWS_SEND=1"]
async fn prod_ews_send_self_send() {
    if std::env::var("MAILBOX_PROD_EWS_SEND").ok().as_deref() != Some("1") {
        eprintln!("跳过：未设置 MAILBOX_PROD_EWS_SEND=1");
        return;
    }
    let paths = AppPaths::default_paths().expect("default paths");
    let store = MailboxStore::open_app_database(&paths).expect("store");
    let accounts = store.list_accounts().expect("accounts");
    let Some(account) = accounts.into_iter().find(|account| {
        account.protocol == ProtocolKind::Exchange && account.status == AccountStatus::Active
    }) else {
        panic!("没有 Active 的 Exchange 账户");
    };
    let domain = account
        .email
        .split_once('@')
        .map_or("unknown", |(_, domain)| domain);
    let stamp = SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let self_addr = EmailAddress {
        display_name: None,
        address: account.email.clone(),
    };
    let draft = OutboundMessage {
        from: self_addr.clone(),
        to: vec![self_addr],
        cc: vec![],
        bcc: vec![],
        subject: format!("mailbox-ews-probe-{stamp}"),
        text_body: "mailbox ews createitem probe".to_owned(),
        html_body: None,
        attachments: vec![],
        request_read_receipt: false,
        extra_headers: vec![],
    };
    let prepared = ews_send_prepare(&store, &account, &draft, None).expect("ews prepare");
    match ews_send_prepared(prepared).await {
        Ok(message_id) => {
            eprintln!(
                "ews send ok domain={domain} message_id_len={}",
                message_id.len()
            );
        }
        Err(error) => panic!("ews send fail domain={domain} error={error}"),
    }
}

/// 生产环境：对已同步 Exchange 邮件做 `UpdateItem` 已读写回。
/// `MAILBOX_PROD_EWS_WRITE=1 cargo test -p mailbox-app prod_ews_write -- --ignored --nocapture`
#[tokio::test]
#[ignore = "生产探测 MAILBOX_PROD_EWS_WRITE=1"]
async fn prod_ews_write_mark_read() {
    if std::env::var("MAILBOX_PROD_EWS_WRITE").ok().as_deref() != Some("1") {
        eprintln!("跳过：未设置 MAILBOX_PROD_EWS_WRITE=1");
        return;
    }
    let paths = AppPaths::default_paths().expect("default paths");
    let store = MailboxStore::open_app_database(&paths).expect("store");
    let accounts = store.list_accounts().expect("accounts");
    let Some(account) = accounts.into_iter().find(|account| {
        account.protocol == ProtocolKind::Exchange && account.status == AccountStatus::Active
    }) else {
        panic!("没有 Active 的 Exchange 账户");
    };
    let folders = store.list_folders(account.id).expect("folders");
    let mut item_ids = Vec::new();
    for folder in folders {
        let envelopes = store
            .list_message_envelopes_by_folder(folder.id, 20, 0)
            .expect("envelopes");
        for envelope in envelopes {
            if let Ok(Some(body_ref)) = store.message_body_ref(envelope.id)
                && let Some(id) = crate::ews_sync::ews_item_id_from_body_ref(&body_ref)
            {
                item_ids.push(id.to_owned());
            }
        }
        if item_ids.len() >= 8 {
            break;
        }
    }
    assert!(
        !item_ids.is_empty(),
        "没有带 ews-item body_ref 的已同步邮件"
    );
    let (endpoint, username) =
        crate::ews_sync::resolve_ews_endpoint_and_user_pub(&store, &account).expect("endpoint");
    let password = AppSecretStore
        .get_secret(&CredentialTarget::new(
            account.id,
            CredentialKind::ImapPassword,
        ))
        .expect("keyring")
        .expect("exchange password");
    let client = EwsClient::with_config(EwsConnectionConfig::new(endpoint)).expect("client");
    let auth = EwsAuth::Basic { username, password };
    let mut last_error = None;
    for item_id in &item_ids {
        match client
            .update_item_flags(&auth, item_id, "", Some(true), None)
            .await
        {
            Ok(()) => {
                eprintln!("ews write ok tried={}", item_ids.len().min(1));
                return;
            }
            Err(error) => last_error = Some(error),
        }
    }
    panic!(
        "ews updateitem failed after {} item(s): {}",
        item_ids.len(),
        last_error.expect("error")
    );
}
