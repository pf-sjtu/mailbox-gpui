use super::*;

/// 云端地址搜索/浏览（Admin）。不把全站地址灌进本地库；仅返回当前页。
///
/// 空 `query` = 按 `updated_at` 倒序浏览；有关键字则走上游 `query` 过滤。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn temp_mail_address_search(
    request: TempMailAddressSearchRequestDto,
) -> Result<TempMailAddressSearchResultDto, String> {
    require_app_unlocked()?;
    let TempMailAddressSearchRequestDto {
        query,
        limit,
        offset,
    } = request;
    let query = query.unwrap_or_default().trim().to_owned();
    let limit = limit
        .unwrap_or(TEMP_MAIL_SEARCH_DEFAULT_LIMIT)
        .clamp(1, TEMP_MAIL_SEARCH_MAX_LIMIT);
    let offset = offset.unwrap_or(0);
    let admin_password = tempmail_admin_password()?.ok_or_else(|| {
        "未配置临时邮箱 Admin 口令，无法搜索云端地址。请到「设置 → 临时邮箱」填写。".to_owned()
    })?;
    let base = resolve_tempmail_worker_base_url(None)?;
    let client = temp_mail_network_client(base)?;
    let page = client
        .admin_addresses(
            &admin_password,
            limit,
            offset,
            if query.is_empty() {
                None
            } else {
                Some(query.as_str())
            },
        )
        .await
        .map_err(|error| error.to_string())?;

    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let mut local_by_email: HashMap<String, mailbox_core::TempMailLocalAddress> = HashMap::new();
    for item in store
        .list_temp_addresses()
        .map_err(|error| error.to_string())?
    {
        local_by_email.insert(item.address.to_ascii_lowercase(), item);
    }
    let mut pinned_emails: HashSet<String> = HashSet::new();
    for account in store
        .list_accounts()
        .map_err(|error| error.to_string())?
        .into_iter()
        .filter(|account| account.protocol == ProtocolKind::TempEmail)
    {
        pinned_emails.insert(account.email.to_ascii_lowercase());
    }

    let items = page
        .results
        .iter()
        .map(|remote| map_admin_address_dto(remote, &pinned_emails, &local_by_email))
        .collect();
    Ok(TempMailAddressSearchResultDto {
        items,
        total: page.count,
        limit,
        offset,
        query,
    })
}

/// 列出临时地址：本地 + 已 pin 账户优先。
/// admin 只给**已有本地地址**回写 `remote_id`/计数，不再把全站云端地址灌进 UI/DB。
/// 浏览/搜索全站请用 [`temp_mail_address_search`]。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub async fn temp_mail_address_list() -> Result<Vec<TempMailAddressDto>, String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let mut seen = HashSet::new();
    let mut addresses: Vec<TempMailAddressDto> = store
        .list_temp_addresses()
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(TempMailAddressDto::from_local)
        .filter(|address| seen.insert(address.address.to_ascii_lowercase()))
        .collect();

    let mut pinned_emails: HashSet<String> = HashSet::new();
    for account in store
        .list_accounts()
        .map_err(|error| error.to_string())?
        .into_iter()
        .filter(|account| account.protocol == ProtocolKind::TempEmail)
    {
        // 自愈：历史 pin 可能没有 Inbox/Sent 文件夹。
        let _ = ensure_temp_mail_folders(&store, account.id);
        pinned_emails.insert(account.email.to_ascii_lowercase());
        if seen.insert(account.email.to_ascii_lowercase()) {
            addresses.push(temp_mail_account_dto(account));
        } else if let Some(existing) = addresses
            .iter_mut()
            .find(|item| item.address.eq_ignore_ascii_case(&account.email))
        {
            "pinned".clone_into(&mut existing.status);
        }
    }

    if let Some(admin_password) = tempmail_admin_password()? {
        let Ok(base) = resolve_tempmail_worker_base_url(None) else {
            return Ok(addresses);
        };
        let client = temp_mail_network_client(base)?;
        // 单页 admin，仅 enrich 本地已有地址。
        let page = client
            .admin_addresses(&admin_password, TEMP_MAIL_ADMIN_ADDRESS_PAGE, 0, None)
            .await
            .map_err(|error| error.to_string())?;
        for remote in page.results {
            if let Some(existing) = addresses
                .iter_mut()
                .find(|item| item.address.eq_ignore_ascii_case(&remote.address))
            {
                existing.remote_id = Some(remote.id);
                existing.mail_count = remote.mail_count;
                existing.send_count = remote.send_count;
                existing.unread_count = remote.mail_count;
                if existing.status == "cloud_only" || existing.status == "needs_auth" {
                    "imported".clone_into(&mut existing.status);
                }
                let local_id = Uuid::parse_str(&existing.id)
                    .unwrap_or_else(|_| admin_temp_address_id(&remote.address));
                let local = mailbox_core::TempMailLocalAddress {
                    id: local_id,
                    address: remote.address.clone(),
                    domain: temp_address_domain(&remote.address),
                    remote_id: Some(remote.id),
                    label: existing.label.clone(),
                    created_epoch_secs: existing.created_epoch_secs,
                };
                store
                    .upsert_temp_address(&local)
                    .map_err(|error| error.to_string())?;
            }
        }
    }

    // 历史 admin 全量同步会灌入数千条无 JWT 的幽灵地址，UI 无法使用。
    // 列表只保留：已 pin、有 JWT、用户本地创建、或当前已知有邮件。
    addresses.retain(|item| {
        if item.status == "pinned" || pinned_emails.contains(&item.address.to_ascii_lowercase()) {
            return true;
        }
        if item.created_epoch_secs > 0 {
            return true;
        }
        if item.mail_count > 0 {
            return true;
        }
        Uuid::parse_str(&item.id)
            .ok()
            .and_then(|id| temp_mail_jwt(id).ok())
            .is_some()
    });
    // pinned / 有邮件 / 新建 优先
    addresses.sort_by(|a, b| {
        let rank = |item: &TempMailAddressDto| {
            let pinned = i32::from(item.status == "pinned");
            let has_mail = i32::from(item.mail_count > 0);
            let created = i32::from(item.created_epoch_secs > 0);
            (pinned * 4) + (has_mail * 2) + created
        };
        rank(b)
            .cmp(&rank(a))
            .then_with(|| b.mail_count.cmp(&a.mail_count))
            .then_with(|| a.address.cmp(&b.address))
    });

    Ok(addresses)
}

/// 轮询拉取某临时地址的邮件列表（小分页；列表不做 raw 扫码）。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn temp_mail_fetch(
    request: TempMailFetchRequestDto,
) -> Result<Vec<TempMailMessageDto>, String> {
    require_app_unlocked()?;
    let TempMailFetchRequestDto {
        temp_address_id,
        worker_base_url,
        limit,
        offset,
    } = request;
    let temp_address_id = Uuid::parse_str(&temp_address_id).map_err(|error| error.to_string())?;
    let base = resolve_tempmail_worker_base_url(worker_base_url)?;
    let client = temp_mail_network_client(base)?;
    let jwt = temp_mail_jwt_or_admin(temp_address_id, &client).await?;
    let mails = client
        .list_mails(
            &jwt,
            limit.unwrap_or(TEMP_MAIL_DEFAULT_MAIL_LIMIT),
            offset.unwrap_or(0),
        )
        .await
        .map_err(|error| error.to_string())?;
    Ok(mails.into_iter().map(map_temp_mail_message).collect())
}

/// 读取单封临时邮件详情（解析 text/html；详情才做验证码启发式）。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn temp_mail_message_detail(
    request: TempMailMessageDetailRequestDto,
) -> Result<TempMailMessageDetailDto, String> {
    require_app_unlocked()?;
    let TempMailMessageDetailRequestDto {
        temp_address_id,
        mail_id,
        worker_base_url,
    } = request;
    let temp_address_id = Uuid::parse_str(&temp_address_id).map_err(|error| error.to_string())?;
    let base = resolve_tempmail_worker_base_url(worker_base_url)?;
    let client = temp_mail_network_client(base)?;
    let jwt = temp_mail_jwt_or_admin(temp_address_id, &client).await?;
    let mail = client
        .mail_detail(&jwt, mail_id)
        .await
        .map_err(|error| error.to_string())?;
    let (text, html) = parse_temp_mail_body(&mail.raw);
    let extracts = map_ai_extracts(mail.ai_extracts);
    // 验证码只扫主题+解析后的纯文本，禁止扫完整 MIME/CSS。
    let mut codes = temp_mail_detail_codes(&mail.subject, &text, mail.server_codes);
    if codes.is_empty() {
        for item in &extracts {
            if item.kind == "auth_code" || item.kind == "code" {
                codes.push(item.value.clone());
            }
        }
        codes.dedup();
    }
    Ok(TempMailMessageDetailDto {
        id: mail.id,
        source: fix_utf8_mojibake(&mail.source),
        subject: fix_utf8_mojibake(&mail.subject),
        created_at: mail.created_at,
        raw: Some(mail.raw),
        text: Some(text),
        html,
        codes,
        extracts,
    })
}

/// 解析本地临时地址邮箱字符串。
pub(crate) fn temp_mail_address_email(temp_address_id: Uuid) -> Result<String, String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    if let Some(local) = store
        .list_temp_addresses()
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|item| item.id == temp_address_id)
    {
        return Ok(local.address);
    }
    // pin 后 id 可能等于 TempEmail 账户 id
    if let Some(account) = store
        .list_accounts()
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|account| {
            account.id == temp_address_id && account.protocol == ProtocolKind::TempEmail
        })
    {
        return Ok(account.email);
    }
    Err("temp address not found".to_owned())
}

/// 读取临时邮箱已发送记录。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn temp_mail_sendbox(
    request: TempMailSendboxRequestDto,
) -> Result<Vec<TempMailSentDto>, String> {
    require_app_unlocked()?;
    let TempMailSendboxRequestDto {
        temp_address_id,
        worker_base_url,
        limit,
        offset,
    } = request;
    let temp_address_id = Uuid::parse_str(&temp_address_id).map_err(|error| error.to_string())?;
    let base = resolve_tempmail_worker_base_url(worker_base_url)?;
    let client = temp_mail_network_client(base)?;
    let jwt = temp_mail_jwt_or_admin(temp_address_id, &client).await?;
    let sent = client
        .sendbox(
            &jwt,
            limit.unwrap_or(TEMP_MAIL_DEFAULT_MAIL_LIMIT),
            offset.unwrap_or(0),
        )
        .await
        .map_err(|error| error.to_string())?;
    Ok(sent
        .into_iter()
        .map(|mail| TempMailSentDto {
            id: mail.id,
            to_mail: mail.to_mail,
            to_name: mail.to_name,
            subject: mail.subject,
            created_at: mail.created_at,
            status: mail.status,
            content: mail.content,
            is_html: mail.is_html,
        })
        .collect())
}
