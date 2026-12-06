use super::*;

/// 生产环境：Exchange 邮件 `MoveItem` 往返（junkemail → 原夹）。
#[tokio::test]
#[ignore = "生产探测 MAILBOX_PROD_EWS_WRITE=1"]
async fn prod_ews_write_move_roundtrip() {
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
    let inbox = folders
        .iter()
        .find(|folder| {
            folder
                .special_use
                .is_some_and(|use_kind| use_kind == SpecialUse::Inbox)
        })
        .expect("inbox");
    let junk = folders
        .iter()
        .find(|folder| {
            folder
                .special_use
                .is_some_and(|use_kind| use_kind == SpecialUse::Junk)
        })
        .expect("junk");
    let envelopes = store
        .list_message_envelopes_by_folder(inbox.id, 20, 0)
        .expect("inbox envelopes");
    let mut item_ids = Vec::new();
    for envelope in envelopes {
        if let Ok(Some(body_ref)) = store.message_body_ref(envelope.id)
            && let Some(id) = crate::ews_sync::ews_item_id_from_body_ref(&body_ref)
        {
            item_ids.push(id.to_owned());
        }
    }
    assert!(!item_ids.is_empty(), "inbox 没有带 ews-item 的邮件");
    let (to_junk_dist, to_junk_id) =
        crate::ews_sync::ews_move_target_from_folder_path(&junk.path).expect("junk target");
    let (to_inbox_dist, to_inbox_id) =
        crate::ews_sync::ews_move_target_from_folder_path(&inbox.path).expect("inbox target");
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
            .move_item(
                &auth,
                item_id,
                to_junk_dist.as_deref(),
                to_junk_id.as_deref(),
            )
            .await
        {
            Ok(new_id) => {
                client
                    .move_item(
                        &auth,
                        &new_id,
                        to_inbox_dist.as_deref(),
                        to_inbox_id.as_deref(),
                    )
                    .await
                    .expect("move back to inbox");
                eprintln!("ews move roundtrip ok tried={}", item_ids.len());
                return;
            }
            Err(error) => last_error = Some(error),
        }
    }
    panic!(
        "ews moveitem failed after {} item(s): {}",
        item_ids.len(),
        last_error.expect("error")
    );
}

/// 生产环境：列出地址、读信、pin（需本机已配置 `temp_mail` + keyring）。
/// `MAILBOX_TEMPMAIL_PROD_PROBE=1 cargo test -p mailbox-app prod_tempmail -- --ignored --nocapture`
#[tokio::test]
#[ignore = "生产探测 MAILBOX_TEMPMAIL_PROD_PROBE=1"]
async fn prod_tempmail_list_fetch_pin() {
    if std::env::var("MAILBOX_TEMPMAIL_PROD_PROBE").ok().as_deref() != Some("1") {
        eprintln!("跳过：未设置 MAILBOX_TEMPMAIL_PROD_PROBE=1");
        return;
    }
    let list = temp_mail_address_list()
        .await
        .expect("temp_mail_address_list");
    eprintln!("addresses={}", list.len());
    for item in list.iter().take(8) {
        eprintln!(
            "  {} status={} remote_id={:?} mail_count={} id={}",
            item.address, item.status, item.remote_id, item.mail_count, item.id
        );
    }
    let target = list
        .iter()
        .find(|a| a.address.contains("github02"))
        .or_else(|| list.first())
        .expect("至少有一个临时地址");
    let mails = temp_mail_fetch(TempMailFetchRequestDto {
        temp_address_id: target.id.clone(),
        worker_base_url: None,
        limit: Some(10),
        offset: Some(0),
    })
    .await
    .expect("temp_mail_fetch");
    eprintln!("fetch {} mails for {}", mails.len(), target.address);
    for mail in mails.iter().take(3) {
        eprintln!(
            "  id={} subject={} source={}",
            mail.id, mail.subject, mail.source
        );
    }
    assert!(
        !mails.is_empty() || target.mail_count == 0,
        "有 mail_count 时列表不应为空"
    );
    if let Some(mail) = mails.first() {
        let detail = temp_mail_message_detail(TempMailMessageDetailRequestDto {
            temp_address_id: target.id.clone(),
            mail_id: mail.id,
            worker_base_url: None,
        })
        .await
        .expect("temp_mail_message_detail");
        eprintln!(
            "detail subject={} text_len={} html={}",
            detail.subject,
            detail.text.as_ref().map_or(0, String::len),
            detail.html.is_some()
        );
        assert!(!detail.subject.is_empty() || detail.raw.is_some());
    }
    let pin = temp_mail_pin_address(TempMailPinAddressRequestDto {
        temp_address_id: target.id.clone(),
    })
    .await
    .expect("temp_mail_pin_address");
    eprintln!(
        "pin account={} inbox={:?} synced={}",
        pin.account_id, pin.inbox_folder_id, pin.synced_count
    );
    assert!(pin.pinned);
    assert!(pin.inbox_folder_id.is_some());
    assert!(pin.synced_count > 0 || mails.is_empty());
}

/// 一次性把外部配置导入 mailbox 自己的配置（settings.json + keyring），走真实代码路径。
/// 默认 `#[ignore]`，由环境变量触发：
/// `MAILBOX_IMPORT_WORKER_DOMAIN=.. MAILBOX_IMPORT_EMAIL_DOMAIN=.. [MAILBOX_IMPORT_ADMIN_PASSWORD=..]`
#[test]
#[ignore = "一次性配置导入，由 MAILBOX_IMPORT_* 环境变量触发"]
fn import_tempmail_config_from_env() {
    let Ok(worker_domain) = std::env::var("MAILBOX_IMPORT_WORKER_DOMAIN") else {
        eprintln!("跳过：未设置 MAILBOX_IMPORT_WORKER_DOMAIN");
        return;
    };
    let email_domain = std::env::var("MAILBOX_IMPORT_EMAIL_DOMAIN").unwrap_or_default();
    let admin_password = std::env::var("MAILBOX_IMPORT_ADMIN_PASSWORD").ok();
    let status = tempmail_config_set(TempMailConfigSetRequestDto {
        worker_domain,
        email_domain,
        admin_password,
        auto_grant_send: None,
        auto_grant_balance: None,
    })
    .expect("配置应写入成功");
    eprintln!(
        "已写入 mailbox 配置 -> worker={:?} email={:?} has_admin={}",
        status.worker_domain, status.email_domain, status.has_admin_password
    );
    assert!(status.worker_domain.is_some());
}
