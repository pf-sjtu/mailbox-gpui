use super::*;

/// 账户处理配置。
///
/// # Errors
///
/// 请求校验或底层操作失败时返回错误字符串。
pub async fn account_resolve_config(
    request: AccountConfigRequestDto,
) -> Result<AccountResolvedConfigDto, String> {
    crate::network_policy::require_network_access_str()?;
    let engine = AccountConfigEngine::built_in(Duration::from_secs(15))
        .map_err(|error| error.to_string())?;
    let overrides = request.to_overrides()?;
    let resolution = engine
        .resolve(&request.email, &overrides)
        .await
        .map_err(|error| error.to_string())?;

    Ok(AccountResolvedConfigDto::from_resolution(resolution))
}

/// 归一化并校验邮箱地址；返回小写形式。
pub(crate) fn normalize_account_email(email: &str) -> Result<String, String> {
    let normalized = email.trim().to_ascii_lowercase();
    let valid = normalized.split_once('@').is_some_and(|(local, domain)| {
        !local.is_empty()
            && domain.contains('.')
            && !domain.starts_with('.')
            && !domain.ends_with('.')
    });
    if !valid {
        return Err("邮箱地址格式无效，请输入完整地址（如 you@example.com）。".to_owned());
    }
    Ok(normalized)
}

/// 未显式指定 `auth_type` 时按解析结果推断：OAuth 提示 → OAuth2，其余 → 授权码/密码。
pub(crate) fn infer_auth_type_for_resolution(
    requested: Option<&str>,
    resolution: &AccountConfigResolution,
) -> Result<AuthType, String> {
    if let Some(value) = requested.filter(|value| !value.trim().is_empty()) {
        return parse_auth_type(Some(value));
    }
    let is_oauth = oauth_provider_for_resolution(resolution.source, &resolution.config).is_some()
        || resolution
            .config
            .auth_hint
            .to_ascii_lowercase()
            .contains("oauth");
    Ok(if is_oauth {
        AuthType::OAuth2
    } else {
        AuthType::AppPassword
    })
}

/// 准备新增账户并保存可恢复的配置状态。
///
/// # Errors
///
/// 账户配置校验、密钥访问、远端认证或保存状态失败时返回错误字符串。
pub async fn account_prepare_add(
    request: AccountPrepareAddRequestDto,
) -> Result<AccountPrepareAddDto, String> {
    crate::network_policy::require_network_access_str()?;
    let config_request = request.to_config_request();
    let email = normalize_account_email(&config_request.email)?;
    let engine = AccountConfigEngine::built_in(Duration::from_secs(15))
        .map_err(|error| error.to_string())?;
    let overrides = config_request.to_overrides()?;
    let resolution = engine
        .resolve(&email, &overrides)
        .await
        .map_err(|error| error.to_string())?;
    let auth_type = infer_auth_type_for_resolution(request.auth_type.as_deref(), &resolution)?;
    let display_name = request
        .display_name
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| email.clone());

    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;

    let account_id = Uuid::new_v4();
    let account = Account {
        id: account_id,
        email,
        display_name,
        protocol: resolution.config.protocol,
        auth_type,
        status: AccountStatus::NeedsAuth,
    };
    let server_config = AccountServerConfig::from_resolved(
        account_id,
        source_as_str(resolution.source),
        resolution.config.clone(),
    );
    store
        .insert_prepared_account(
            &account,
            &server_config,
            &Identity {
                id: Uuid::new_v4(),
                account_id,
                display_name: account.display_name.clone(),
                reply_to: Some(EmailAddress {
                    display_name: Some(account.display_name.clone()),
                    address: account.email.clone(),
                }),
                signature_id: None,
                is_default: true,
            },
        )
        .map_err(|error| error.to_string())?;

    Ok(AccountPrepareAddDto {
        account_id: account_id.to_string(),
        created: true,
        config: AccountResolvedConfigDto::from_resolution(resolution),
    })
}

/// 验证已准备账户的真实连接，并完成启用。
///
/// # Errors
///
/// 账户配置校验、密钥访问、远端认证或保存状态失败时返回错误字符串。
pub async fn account_validate_prepared(
    request: AccountValidatePreparedRequestDto,
) -> Result<AccountValidatePreparedDto, String> {
    crate::network_policy::require_network_access_str()?;
    let account_id = Uuid::parse_str(&request.account_id).map_err(|error| error.to_string())?;
    require_app_unlocked()?;
    let _foreground = crate::runtime::acquire_foreground(account_id).await?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let account = crate::sync_commands::load_account(&store, account_id)?;
    if account.status == AccountStatus::PendingCleanup {
        return Err("ACCOUNT_PENDING_CLEANUP: 账户正在删除".to_owned());
    }

    let mut server_config = store
        .account_server_config(account_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("server config missing for account {account_id}"))?;
    let username = request.username.trim();
    let username = if username.is_empty() {
        server_config
            .incoming_username
            .clone()
            .unwrap_or_else(|| account.email.clone())
    } else {
        username.to_owned()
    };
    if username.is_empty() || request.imap_secret.trim().is_empty() {
        return Err("请输入收信用户名和密码。".to_owned());
    }
    let smtp_username = request
        .smtp_username
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .or_else(|| server_config.outgoing_username.clone())
        .unwrap_or_else(|| username.clone());
    server_config.incoming_username = Some(username.clone());
    server_config.outgoing_username = Some(smtp_username.clone());
    let smtp_password = request
        .smtp_secret
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(&request.imap_secret);
    let is_exchange = account.protocol == ProtocolKind::Exchange;
    let validate_smtp = !is_exchange && request.validate_smtp.unwrap_or(true);
    if is_exchange {
        if let Some(host) = exchange_host_hint_from_env(&account.email) {
            "exchange_env".clone_into(&mut server_config.source);
            server_config.incoming.host = host;
            server_config.incoming.port =
                exchange_port_hint_from_env(&account.email).unwrap_or(443);
        }
        validate_exchange_prepared(&server_config, &username, &request.imap_secret).await?;
    } else {
        crate::sync_commands::validate_incoming_password(
            &store,
            &account,
            &server_config,
            &username,
            &request.imap_secret,
        )?
        .await
        .map_err(|error| format!("收信验证失败：{error}"))?;
        if validate_smtp {
            let outgoing = server_config.outgoing.clone();
            let smtp_user = smtp_username.clone();
            let smtp_secret = smtp_password.to_owned();
            let auth_hint = server_config.auth_hint.clone();
            crate::platform::spawn_blocking(move || {
                protocol_probe::validate_smtp_login(
                    &outgoing,
                    &smtp_user,
                    &smtp_secret,
                    Duration::from_secs(30),
                )
                .map_err(|error| {
                    format!(
                        "SMTP_VALIDATION_FAILED: 发信验证失败：{}",
                        format_validation_error(&error, &auth_hint)
                    )
                })
            })
            .await
            .map_err(|error| error.to_string())??;
        }
    }

    require_app_unlocked()?;
    let mut credentials = vec![(CredentialKind::ImapPassword, request.imap_secret.as_str())];
    if validate_smtp {
        credentials.push((CredentialKind::SmtpPassword, smtp_password));
    }
    activate_with_credentials(
        &store,
        &paths,
        &AppSecretStore,
        &server_config,
        !is_exchange && !validate_smtp,
        &credentials,
    )?;
    if is_exchange {
        let _ = crate::ews_sync::seed_exchange_folders_if_needed(&store, account_id);
    }
    Ok(AccountValidatePreparedDto {
        account_id: account_id.to_string(),
        imap_ok: true,
        smtp_ok: validate_smtp.then_some(true),
        status: "active".to_owned(),
    })
}

async fn validate_exchange_prepared(
    config: &AccountServerConfig,
    username: &str,
    password: &str,
) -> Result<(), String> {
    let endpoint = crate::ews_sync::ews_endpoint_from_incoming(&config.incoming)?;
    let client = EwsClient::with_config(EwsConnectionConfig::new(endpoint))
        .map_err(|error| error.to_string())?;
    let auth = EwsAuth::Basic {
        username: username.to_owned(),
        password: password.to_owned(),
    };
    tokio::time::timeout(Duration::from_secs(20), client.find_folders(&auth))
        .await
        .map_err(|_| "Exchange EWS 文件夹探测超时（20 秒）".to_owned())?
        .map_err(|error| format!("Exchange EWS 探测失败：{error}"))?;
    Ok(())
}

pub(super) fn activate_with_credentials(
    store: &MailboxStore,
    paths: &AppPaths,
    secrets: &impl SecretStore,
    config: &AccountServerConfig,
    receive_only: bool,
    credentials: &[(CredentialKind, &str)],
) -> Result<(), String> {
    super::journal::activate(store, paths, secrets, config, receive_only, credentials)
}

/// 从开发环境 `.env` / 进程环境读取 `MAILBOX_ACCOUNT_<EMAIL>_EXCHANGE_HOST`。
pub(crate) fn exchange_host_hint_from_env(email: &str) -> Option<String> {
    let key = format!(
        "MAILBOX_ACCOUNT_{}_EXCHANGE_HOST",
        env_account_key_part(email)
    );
    std::env::var(key)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

pub(crate) fn exchange_port_hint_from_env(email: &str) -> Option<u16> {
    let key = format!(
        "MAILBOX_ACCOUNT_{}_EXCHANGE_PORT",
        env_account_key_part(email)
    );
    std::env::var(key).ok().and_then(|s| s.trim().parse().ok())
}

pub(crate) fn env_account_key_part(email: &str) -> String {
    email
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
pub(crate) fn set_exchange_needs_auth(
    store: &MailboxStore,
    account_id: Uuid,
) -> Result<(), String> {
    store
        .update_account_status(account_id, AccountStatus::NeedsAuth)
        .map_err(|error| error.to_string())
}
