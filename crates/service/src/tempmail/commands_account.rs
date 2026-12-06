use super::*;

/// 持久化临时邮箱服务配置：域名写 `settings.json`，admin 口令写 keyring。
///
/// # Errors
///
/// 解析配置、校验请求或执行所请求的配置操作失败时返回错误字符串。
pub fn tempmail_config_set(
    request: TempMailConfigSetRequestDto,
) -> Result<TempMailConfigStatusDto, String> {
    require_app_unlocked()?;
    let TempMailConfigSetRequestDto {
        worker_domain,
        email_domain,
        admin_password,
        auto_grant_send,
        auto_grant_balance,
    } = request;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    AppConfig::update_at_paths(&paths, |config| {
        config.temp_mail.worker_domain = Some(worker_domain.trim().to_owned());
        config.temp_mail.email_domain = Some(email_domain.trim().to_owned());
        if let Some(flag) = auto_grant_send {
            config.temp_mail.auto_grant_send = flag;
        }
        if let Some(balance) = auto_grant_balance {
            config.temp_mail.auto_grant_balance = balance.clamp(1, 10_000);
        }
    })
    .map_err(|error| error.to_string())?;
    if let Some(password) = admin_password
        .map(|password| password.trim().to_owned())
        .filter(|password| !password.is_empty())
    {
        AppSecretStore
            .set_secret(&tempmail_admin_target(), &password)
            .map_err(|error| error.to_string())?;
    }
    tempmail_config_status()
}

/// 返回临时邮箱配置状态（域名 + 是否已存 admin 口令，不回显口令）。
///
/// # Errors
///
/// 解析配置、校验请求或执行所请求的配置操作失败时返回错误字符串。
pub fn tempmail_config_status() -> Result<TempMailConfigStatusDto, String> {
    require_app_unlocked()?;
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    let has_admin_password = tempmail_admin_password()?.is_some();
    Ok(TempMailConfigStatusDto {
        global_inbox_enabled: config.temp_mail.global_inbox_enabled,
        worker_domain: config.temp_mail.worker_domain,
        email_domain: config.temp_mail.email_domain,
        has_admin_password,
        auto_grant_send: config.temp_mail.auto_grant_send,
        auto_grant_balance: config.temp_mail.auto_grant_balance,
    })
}

/// 读取临时邮箱服务开放设置（域名/版本），兼作连通性校验。
///
/// # Errors
///
/// 验证请求或执行对应的本地及远端操作失败时返回错误字符串。
pub async fn temp_mail_settings(
    request: TempMailSettingsRequestDto,
) -> Result<TempMailSettingsDto, String> {
    let base = resolve_tempmail_worker_base_url(request.worker_base_url)?;
    let client = temp_mail_network_client(base)?;
    let settings = client.settings().await.map_err(|error| error.to_string())?;
    Ok(TempMailSettingsDto {
        domains: settings.domains,
        version: settings.version,
    })
}

/// 创建临时地址：服务端取 JWT → JWT 写 keyring → 地址元数据落库。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn temp_mail_create_address(
    request: TempMailCreateRequestDto,
) -> Result<TempMailAddressDto, String> {
    require_app_unlocked()?;
    let TempMailCreateRequestDto {
        worker_base_url,
        name,
        domain,
        label,
    } = request;
    let base = resolve_tempmail_worker_base_url(worker_base_url)?;
    let client = temp_mail_network_client(base)?;
    let created = client
        .create_address(name.as_deref(), domain.as_deref())
        .await
        .map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let existing = store
        .list_temp_addresses()
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|address| address.address.eq_ignore_ascii_case(&created.address));
    let id = existing.as_ref().map_or_else(
        || admin_temp_address_id(&created.address),
        |address| address.id,
    );
    // 地址级 JWT 写 keyring（target: mailbox/<temp_address_id>/temp_email_jwt），不落库。
    AppSecretStore
        .set_secret(
            &CredentialTarget::new(id, CredentialKind::TempEmailJwt),
            &created.jwt,
        )
        .map_err(|error| error.to_string())?;
    let domain = created
        .address
        .split_once('@')
        .map_or_else(String::new, |(_, domain)| domain.to_owned());
    let local = mailbox_core::TempMailLocalAddress {
        id,
        address: existing
            .as_ref()
            .map_or(created.address, |address| address.address.clone()),
        domain,
        remote_id: existing.as_ref().and_then(|address| address.remote_id),
        label: label.or_else(|| existing.as_ref().and_then(|address| address.label.clone())),
        created_epoch_secs: match existing {
            Some(address) => address.created_epoch_secs,
            None => current_epoch_secs().map_err(|error| error.to_string())?,
        },
    };
    store
        .upsert_temp_address(&local)
        .map_err(|error| error.to_string())?;
    Ok(TempMailAddressDto::from_local(local))
}

/// 引入云端地址到本地：upsert + admin JWT，返回可用于 fetch/pin 的本地 DTO。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn temp_mail_adopt_address(
    request: TempMailAdoptAddressRequestDto,
) -> Result<TempMailAddressDto, String> {
    require_app_unlocked()?;
    let TempMailAdoptAddressRequestDto {
        remote_id,
        address,
        label,
    } = request;
    if remote_id <= 0 {
        return Err("remote_id 无效".to_owned());
    }
    let admin_password = tempmail_admin_password()?.ok_or_else(|| {
        "未配置临时邮箱 Admin 口令，无法引入云端地址。请到「设置 → 临时邮箱」填写。".to_owned()
    })?;
    let base = resolve_tempmail_worker_base_url(None)?;
    let client = temp_mail_network_client(base)?;

    // 优先用调用方传入的 address；否则用 query 按 id 不可用，退而用 show_password 前需 address。
    let address = address
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "引入云端地址需要完整 address 字段".to_owned())?;
    if !address.contains('@') {
        return Err(format!("地址格式无效: {address}"));
    }

    let jwt = client
        .admin_show_password(remote_id, &admin_password)
        .await
        .map_err(|error| error.to_string())?;

    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;

    // 若本地已有同邮箱记录则复用 id
    let existing = store
        .list_temp_addresses()
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|item| item.address.eq_ignore_ascii_case(&address));
    let local_id = existing
        .as_ref()
        .map_or_else(|| admin_temp_address_id(&address), |item| item.id);
    let created_epoch_secs = existing
        .as_ref()
        .map(|item| item.created_epoch_secs)
        .filter(|v| *v > 0)
        .unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        });
    let merged_label = label
        .filter(|s| !s.trim().is_empty())
        .or_else(|| existing.as_ref().and_then(|item| item.label.clone()));
    let local = mailbox_core::TempMailLocalAddress {
        id: local_id,
        address: existing
            .as_ref()
            .map_or_else(|| address.clone(), |local| local.address.clone()),
        domain: temp_address_domain(&address),
        remote_id: Some(remote_id),
        label: merged_label.clone(),
        created_epoch_secs,
    };
    store_temp_mail_jwt(local_id, &jwt)?;
    store
        .upsert_temp_address(&local)
        .map_err(|error| error.to_string())?;

    let pinned = store
        .list_accounts()
        .map_err(|error| error.to_string())?
        .into_iter()
        .any(|account| {
            account.protocol == ProtocolKind::TempEmail
                && account.email.eq_ignore_ascii_case(&address)
        });

    Ok(TempMailAddressDto {
        id: local_id.to_string(),
        address,
        domain: local.domain,
        remote_id: Some(remote_id),
        label: merged_label,
        created_epoch_secs,
        include_in_unified: false,
        status: if pinned {
            "pinned".to_owned()
        } else {
            "active".to_owned()
        },
        unread_count: 0,
        last_polled_at: None,
        mail_count: 0,
        send_count: 0,
        latest_mail: None,
    })
}

/// 将临时邮件提升为正式本地邮件信封 + 正文 blob，供统一收件箱打开。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn temp_mail_pin_to_mailbox(
    request: TempMailPinRequestDto,
) -> Result<TempMailPinResultDto, String> {
    require_app_unlocked()?;
    let TempMailPinRequestDto {
        temp_address_id,
        mail_id,
        target_account_id,
        target_folder_id,
    } = request;
    let temp_address_id = Uuid::parse_str(&temp_address_id).map_err(|error| error.to_string())?;
    let target_account_id =
        Uuid::parse_str(&target_account_id).map_err(|error| error.to_string())?;
    let base = resolve_tempmail_worker_base_url(None)?;
    let client = temp_mail_network_client(base)?;
    let jwt = temp_mail_jwt_or_admin(temp_address_id, &client).await?;
    let mail = client
        .mail_detail(&jwt, mail_id)
        .await
        .map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let blobs = BlobStore::open_app_blobs(&paths).map_err(|error| error.to_string())?;
    let target_folder_id = if let Some(folder_id) = target_folder_id {
        Uuid::parse_str(&folder_id).map_err(|error| error.to_string())?
    } else {
        store
            .list_folders(target_account_id)
            .map_err(|error| error.to_string())?
            .into_iter()
            .find(|folder| folder.special_use == Some(SpecialUse::Inbox))
            .map(|folder| folder.id)
            .ok_or_else(|| "target account has no inbox folder".to_owned())?
    };
    // 主题加前缀，便于在正式收件箱识别来源；落库前先修 mojibake。
    let mut mail = mail;
    mail.subject = fix_utf8_mojibake(&mail.subject);
    mail.source = fix_utf8_mojibake(&mail.source);
    if !mail.subject.starts_with("[临时邮箱]") {
        mail.subject = format!("[临时邮箱] {}", mail.subject);
    }
    let message_id = persist_temp_mail_message(
        &store,
        &blobs,
        target_account_id,
        target_folder_id,
        temp_address_id,
        &mail,
        true,
    )?;
    Ok(TempMailPinResultDto {
        message_id: message_id.to_string(),
        temp_mail_id: mail_id,
        pinned: true,
    })
}

/// 删除临时地址：先请求 upstream 删除，再清 keyring JWT + 删本地记录。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn temp_mail_address_delete(request: TempMailDeleteRequestDto) -> Result<bool, String> {
    require_app_unlocked()?;
    let TempMailDeleteRequestDto { id } = request;
    let id = Uuid::parse_str(&id).map_err(|error| error.to_string())?;
    let base = resolve_tempmail_worker_base_url(None)?;
    let client = temp_mail_network_client(base)?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let deleted_remote = if let Ok(jwt) = temp_mail_jwt(id) {
        client
            .delete_address(&jwt)
            .await
            .map_err(|error| error.to_string())?
    } else {
        let remote_id = store
            .list_temp_addresses()
            .map_err(|error| error.to_string())?
            .into_iter()
            .find(|address| address.id == id)
            .and_then(|address| address.remote_id)
            .ok_or_else(|| "temp mail jwt not found and remote address id is unknown".to_owned())?;
        let admin_password = tempmail_admin_password()?
            .ok_or_else(|| "temp mail admin password not configured".to_owned())?;
        client
            .admin_delete_address(remote_id, &admin_password)
            .await
            .map_err(|error| error.to_string())?
    };
    if !deleted_remote {
        return Err("服务端未确认删除临时地址，本地地址与邮件仍可查看。".to_owned());
    }
    if store
        .list_accounts()
        .map_err(|error| error.to_string())?
        .into_iter()
        .any(|account| account.id == id && account.protocol == ProtocolKind::TempEmail)
    {
        crate::account::remove_account_with_store(&store, &paths, &AppSecretStore, id)?;
    } else {
        AppSecretStore
            .delete_secret(&CredentialTarget::new(id, CredentialKind::TempEmailJwt))
            .map_err(|error| error.to_string())?;
    }
    store
        .delete_temp_address(id)
        .map_err(|error| error.to_string())?;
    Ok(true)
}
