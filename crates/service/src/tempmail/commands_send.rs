use super::*;

/// 使用临时邮箱远端发送通道发信。
///
/// 策略（与 `cloudflare_temp_email` 源码对齐）：
/// 1. 解析地址邮箱 + JWT（必要时 Admin `show_password`）
/// 2. 若开启 `auto_grant` 且有 Admin：先补 `address_sender` 额度
/// 3. JWT `/api/send_mail`
/// 4. 失败且有 Admin：回退 `/admin/send_mail`（isAdmin 绕过余额）
/// 5. 所有失败返回**完整可读中文**，禁止只写「请稍后重试」
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
#[allow(
    clippy::too_many_lines,
    reason = "临时邮箱发信需保持用户通道、Admin 回退和中文错误路径完整"
)]
pub async fn temp_mail_send(
    request: TempMailSendRequestDto,
) -> Result<TempMailSendResultDto, String> {
    crate::network_policy::require_network_access_str()?;
    require_app_unlocked()?;
    let TempMailSendRequestDto {
        send_intent_id,
        confirm_previous_not_sent,
        check_intent_only,
        temp_address_id,
        worker_base_url,
        from_name,
        to_name,
        to_mail,
        subject,
        is_html,
        content,
    } = request;

    if to_mail.trim().is_empty() || !to_mail.contains('@') {
        return Err("收件人邮箱无效，请填写完整地址（如 name@example.com）。".to_owned());
    }

    let temp_address_id = Uuid::parse_str(&temp_address_id)
        .map_err(|error| format!("临时地址 ID 无效：{error}。请重新选择地址后再发送。"))?;
    let base = resolve_tempmail_worker_base_url(worker_base_url).map_err(|error| {
        format!("临时邮箱服务未配置：{error}。请到「设置 → 临时邮箱」填写 Worker 域名。")
    })?;
    let client = mailbox_backends::tempmail::TempMailClient::with_base_url(base.clone())
        .map_err(|error| format!("无法创建临时邮箱客户端：{error}"))?;

    let from_mail = temp_mail_address_email(temp_address_id).map_err(|error| {
        format!("找不到本地临时地址记录（{error}）。请先在临时邮箱页刷新地址列表。")
    })?;
    reject_temp_mail_send_if_read_only(temp_address_id, &from_mail, to_mail.trim())?;

    let payload = mailbox_backends::tempmail::TempMailSendRequest {
        from_name,
        to_name,
        to_mail: to_mail.trim().to_owned(),
        subject: if subject.trim().is_empty() {
            "(无主题)".to_owned()
        } else {
            subject
        },
        is_html,
        content,
    };

    if check_intent_only && confirm_previous_not_sent {
        return Err("TEMPMAIL_REQUEST_MODE_INVALID: 只读检查不能同时恢复发送".to_owned());
    }
    let db = crate::database::service().map_err(|error| error.to_string())?;
    let (scope, intent, fingerprint) =
        super::send_tracking::send_keys(&base, &from_mail, send_intent_id.as_deref(), &payload)?;
    if check_intent_only {
        return super::send_tracking::check_tracked_send(db, scope, intent, fingerprint).await;
    }
    super::send_tracking::send_with_tracking(
        db,
        scope,
        intent,
        fingerprint,
        confirm_previous_not_sent,
        || async {
            if let Err(error) = require_app_unlocked() {
                return (Err(error), false);
            }
            let ready = match prepare_temp_mail_send(&client, temp_address_id, &from_mail).await {
                Ok(ready) => ready,
                Err(error) => return (Err(error), false),
            };
            if let Err(error) = require_app_unlocked() {
                return (Err(error), false);
            }
            super::send_channels::send_channels(
                &client,
                &ready.jwt,
                ready.admin.as_deref(),
                &from_mail,
                &payload,
                ready.grant_note,
            )
            .await
        },
    )
    .await
}

struct TempMailSendReady {
    jwt: String,
    admin: Option<String>,
    grant_note: String,
}

/// 此阶段只获取凭据/额度，不调用发送端点；失败可以安全再次尝试。
async fn prepare_temp_mail_send(
    client: &mailbox_backends::tempmail::TempMailClient,
    temp_address_id: Uuid,
    from_mail: &str,
) -> Result<TempMailSendReady, String> {
    let preparation = async {
        let jwt = temp_mail_jwt_or_admin(temp_address_id, client)
            .await
            .map_err(|error| {
                format!(
                    "无法获取地址 JWT（发信鉴权失败）：{error}。\
                 请确认 Admin 密码已保存，或重新打开该地址。"
                )
            })?;

        let app_config = AppConfig::load_default().map_err(|error| error.to_string())?;
        let auto_grant = app_config.temp_mail.auto_grant_send;
        let grant_balance = i64::from(app_config.temp_mail.auto_grant_balance.max(1));
        let admin = tempmail_admin_password()?;

        let mut grant_note = String::new();
        if auto_grant {
            if let Some(admin_password) = admin.as_deref() {
                match client
                    .ensure_send_balance(&jwt, admin_password, from_mail, grant_balance)
                    .await
                {
                    Ok(row) => {
                        grant_note = format!("已自动授予发信额度 balance={}。", row.balance);
                    }
                    Err(error) => {
                        // 不阻断：后面还可 admin 代发
                        grant_note = format!("自动授予额度未成功：{error}。");
                        eprintln!("[tempmail] ensure_send_balance: {error}");
                    }
                }
            } else {
                grant_note.push_str("已开启自动授予，但未配置 Admin 密码，无法补额度。");
            }
        }

        Ok(TempMailSendReady {
            jwt,
            admin,
            grant_note,
        })
    };
    tokio::time::timeout(std::time::Duration::from_mins(1), preparation)
        .await
        .unwrap_or_else(|_| {
            Err("TEMPMAIL_PREPARE_TIMEOUT: 发信准备超时，尚未调用发送端点，可安全重试".to_owned())
        })
}

/// 将临时地址固定为本地 `TempEmail` 账户：建 Inbox/Sent、同步首屏邮件、写 JWT。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
#[allow(
    clippy::too_many_lines,
    reason = "pin 地址需保持账户/文件夹/JWT/首屏同步的连续流程"
)]
pub async fn temp_mail_pin_address(
    request: TempMailPinAddressRequestDto,
) -> Result<TempMailPinAddressResultDto, String> {
    require_app_unlocked()?;
    let temp_address_id =
        Uuid::parse_str(&request.temp_address_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let blobs = BlobStore::open_app_blobs(&paths).map_err(|error| error.to_string())?;
    let address = store
        .list_temp_addresses()
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|item| item.id == temp_address_id)
        .ok_or_else(|| "temp address not found".to_owned())?;
    let base = resolve_tempmail_worker_base_url(None)?;
    let client = temp_mail_network_client(base)?;
    let jwt = temp_mail_jwt_or_admin(temp_address_id, &client).await?;

    let account = if let Some(existing) = store
        .list_accounts()
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|account| {
            account.protocol == ProtocolKind::TempEmail
                && account.email.eq_ignore_ascii_case(&address.address)
        }) {
        store_temp_mail_jwt(existing.id, &jwt)?;
        if existing.id != temp_address_id {
            store_temp_mail_jwt(temp_address_id, &jwt)?;
        }
        existing
    } else {
        let account = Account {
            id: temp_address_id,
            email: address.address.clone(),
            display_name: address
                .label
                .clone()
                .unwrap_or_else(|| address.address.clone()),
            protocol: ProtocolKind::TempEmail,
            auth_type: AuthType::AppPassword,
            status: AccountStatus::Active,
        };
        store
            .insert_account(&account)
            .map_err(|error| error.to_string())?;
        store
            .upsert_identity(&Identity {
                id: temp_identity_id(account.id),
                account_id: account.id,
                display_name: account.display_name.clone(),
                reply_to: Some(EmailAddress {
                    display_name: Some(account.display_name.clone()),
                    address: account.email.clone(),
                }),
                signature_id: None,
                is_default: true,
            })
            .map_err(|error| error.to_string())?;
        store_temp_mail_jwt(account.id, &jwt)?;
        account
    };

    let (inbox, sent) = ensure_temp_mail_folders(&store, account.id)?;

    // 首屏同步：收件 + 发件（sendbox raw 内嵌主题/正文）。
    let mails = client
        .list_mails(&jwt, TEMP_MAIL_DEFAULT_MAIL_LIMIT, 0)
        .await
        .map_err(|error| error.to_string())?;
    let mut synced = 0usize;
    let mut persist_failures = 0usize;
    for mail in &mails {
        match persist_temp_mail_message(
            &store,
            &blobs,
            account.id,
            inbox.id,
            temp_address_id,
            mail,
            false,
        ) {
            Ok(_) => synced += 1,
            Err(_) => persist_failures += 1,
        }
    }
    let sent_mails = client
        .sendbox(&jwt, TEMP_MAIL_DEFAULT_MAIL_LIMIT, 0)
        .await
        .map_err(|error| error.to_string())?;
    for mail in &sent_mails {
        match persist_temp_mail_sent(
            &store,
            &blobs,
            account.id,
            sent.id,
            temp_address_id,
            &account.email,
            mail,
        ) {
            Ok(_) => synced += 1,
            Err(_) => persist_failures += 1,
        }
    }
    if persist_failures > 0 && synced == 0 {
        return Err(format!(
            "临时邮箱已 pin，但 {persist_failures} 封邮件全部落库失败。"
        ));
    }

    Ok(TempMailPinAddressResultDto {
        account_id: account.id.to_string(),
        address: account.email,
        pinned: true,
        inbox_folder_id: Some(inbox.id.to_string()),
        synced_count: i64::try_from(synced).unwrap_or(i64::MAX),
    })
}
