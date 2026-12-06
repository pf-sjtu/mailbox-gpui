use super::*;

/// 用 keyring 凭据做一次 IMAP 登录探测,据此自动刷新账户状态。
///
/// 复用实际收信使用的协议、TLS 和代理配置。认证失败与网络错误分别处理。
///
/// # Errors
///
/// 当账户/配置缺失或本地状态写入失败时返回错误字符串。
pub async fn account_revalidate(
    request: AccountSyncRequestDto,
) -> Result<AccountRevalidateDto, String> {
    crate::network_policy::require_network_access_str()?;
    crate::require_app_unlocked()?;
    let account_id = Uuid::parse_str(&request.account_id).map_err(|error| error.to_string())?;
    // 前台许可：重新验证是用户动作，不应排队等后台收信跑完。
    let _foreground = crate::runtime::acquire_foreground(account_id).await?;
    crate::platform::spawn_blocking(move || revalidate_inner(account_id))
        .await
        .map_err(|error| error.to_string())?
}

#[allow(
    clippy::too_many_lines,
    reason = "账户再验证必须保留凭据、协议探测和状态落库的完整流程"
)]
pub(crate) fn revalidate_inner(account_id: Uuid) -> Result<AccountRevalidateDto, String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = MailboxStore::open_app_database(&paths).map_err(|error| error.to_string())?;
    let account = load_account(&store, account_id)?;
    if account.status == AccountStatus::PendingCleanup {
        return Err("ACCOUNT_PENDING_CLEANUP: 账户正在删除".to_owned());
    }
    // 临时邮箱无 IMAP：有地址 JWT 或 Admin 即可视为可同步，不走 server_config。
    if account.protocol == ProtocolKind::TempEmail {
        let has_jwt = AppSecretStore
            .get_secret(&CredentialTarget::new(
                account_id,
                CredentialKind::TempEmailJwt,
            ))
            .map_err(|error| error.to_string())?
            .is_some();
        if has_jwt {
            store
                .update_account_status(account_id, AccountStatus::Active)
                .map_err(|error| error.to_string())?;
            return Ok(AccountRevalidateDto {
                account_id: account_id.to_string(),
                status: "active".to_owned(),
                imap_ok: false,
                error: None,
            });
        }
        store
            .update_account_status(account_id, AccountStatus::NeedsAuth)
            .map_err(|error| error.to_string())?;
        return Ok(AccountRevalidateDto {
            account_id: account_id.to_string(),
            status: "needs_auth".to_owned(),
            imap_ok: false,
            error: Some(
                "临时邮箱缺少地址 JWT；请到临时邮箱工作区重新打开该地址，或确认 Admin 密码已配置。"
                    .to_owned(),
            ),
        });
    }
    // Exchange/EWS：必须真实 FindFolder 探测，禁止仅凭本地密码标 Active。
    if account.protocol == ProtocolKind::Exchange {
        return revalidate_exchange_account(&store, &account);
    }
    let server_config = load_or_infer_server_config(&store, &account)?;

    let credentials = match resolve_imap_credentials_fresh(account_id, &account) {
        Ok(credentials) => credentials,
        Err(error) => {
            store
                .update_account_status(account_id, AccountStatus::NeedsAuth)
                .map_err(|inner| inner.to_string())?;
            return Ok(AccountRevalidateDto {
                account_id: account_id.to_string(),
                status: "needs_auth".to_owned(),
                imap_ok: false,
                error: Some(error),
            });
        }
    };
    let username = login_username(&account, &server_config);

    let imap_ok = match credentials.secret_kind {
        ImapAuthKind::Password => {
            let validation = validate_incoming_password(
                &store,
                &account,
                &server_config,
                &username,
                &credentials.secret,
            )?;
            run_incoming_probe(validation)
        }
        ImapAuthKind::OAuthAccessToken => {
            let client = build_imap_client(account_id, &server_config, &store)?;
            let secret = credentials.secret;
            run_incoming_probe(async move {
                client
                    .login_xoauth2(&username, &secret)
                    .await
                    .map_err(|error| error.to_string())
            })
        }
    };
    match imap_ok {
        Ok(()) => {
            store
                .update_account_status(account_id, AccountStatus::Active)
                .map_err(|error| error.to_string())?;
            Ok(AccountRevalidateDto {
                account_id: account_id.to_string(),
                status: "active".to_owned(),
                imap_ok: true,
                error: None,
            })
        }
        Err(error) => {
            // Outlook 间歇 `authenticated but not connected`：令牌往往仍有效，勿踢回 needs_auth
            // 导致用户反复授权；保留 Active，同步 worker 稍后重试。
            let outlook_flaky = error
                .to_ascii_lowercase()
                .contains("authenticated but not connected")
                && matches!(credentials.secret_kind, ImapAuthKind::OAuthAccessToken);
            if outlook_flaky {
                store
                    .update_account_status(account_id, AccountStatus::Active)
                    .map_err(|inner| inner.to_string())?;
                return Ok(AccountRevalidateDto {
                    account_id: account_id.to_string(),
                    status: "active".to_owned(),
                    imap_ok: false,
                    error: Some(format!(
                        "{error}（令牌已保留；微软 IMAP 间歇故障，请稍后点「立即同步」重试，无需重复授权）"
                    )),
                });
            }
            let next_status = if crate::runtime::authentication_rejected(&error) {
                AccountStatus::NeedsAuth
            } else {
                account.status
            };
            store
                .update_account_status(account_id, next_status)
                .map_err(|inner| inner.to_string())?;
            Ok(AccountRevalidateDto {
                account_id: account_id.to_string(),
                status: next_status.as_str().to_owned(),
                imap_ok: false,
                error: Some(error),
            })
        }
    }
}

fn run_incoming_probe(
    validation: impl Future<Output = Result<(), String>> + Send + 'static,
) -> Result<(), String> {
    // 独立线程避免在已有异步运行时中嵌套 block_on。
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        let result = runtime.block_on(validation);
        runtime.shutdown_timeout(Duration::from_secs(2));
        result
    })
    .join()
    .unwrap_or_else(|_| Err("收信探测线程失败".to_owned()))
}

pub(crate) fn revalidate_exchange_account(
    store: &MailboxStore,
    account: &Account,
) -> Result<AccountRevalidateDto, String> {
    let account_id = account.id;
    let (endpoint, username) =
        match crate::ews_sync::resolve_ews_endpoint_and_user_pub(store, account) {
            Ok(value) => value,
            Err(error) => {
                store
                    .update_account_status(account_id, AccountStatus::NeedsAuth)
                    .map_err(|status_error| format!("{error}; 更新账户状态失败：{status_error}"))?;
                return Ok(AccountRevalidateDto {
                    account_id: account_id.to_string(),
                    status: "needs_auth".to_owned(),
                    imap_ok: false,
                    error: Some(error),
                });
            }
        };
    let auth = match crate::ews_sync::ews_auth_for_account(account, username.clone()) {
        Ok(auth) => auth,
        Err(error) => {
            store
                .update_account_status(account_id, AccountStatus::NeedsAuth)
                .map_err(|status_error| format!("{error}; 更新账户状态失败：{status_error}"))?;
            return Ok(AccountRevalidateDto {
                account_id: account_id.to_string(),
                status: "needs_auth".to_owned(),
                imap_ok: false,
                error: Some(error),
            });
        }
    };
    let probe_endpoint = endpoint.clone();

    // 独立 OS 线程 + current-thread runtime，避免在 spawn_blocking 上嵌套 block_on。
    let probe = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        let result = runtime.block_on(async {
            let client = EwsClient::with_config(EwsConnectionConfig::new(probe_endpoint))
                .map_err(|error| error.to_string())?;
            tokio::time::timeout(Duration::from_secs(20), client.find_folders(&auth))
                .await
                .map_err(|_| "Exchange EWS 文件夹探测超时（20s）".to_owned())?
                .map_err(|error| error.to_string())
                .map(|_| ())
        });
        runtime.shutdown_timeout(Duration::from_secs(2));
        result
    })
    .join()
    .unwrap_or_else(|_| Err("Exchange EWS 探测线程失败".to_owned()));

    if let Err(error) = probe {
        let next_status = if crate::runtime::authentication_rejected(&error) {
            AccountStatus::NeedsAuth
        } else {
            account.status
        };
        store
            .update_account_status(account_id, next_status)
            .map_err(|status_error| {
                format!("Exchange EWS 探测失败：{error}; 更新账户状态失败：{status_error}")
            })?;
        return Ok(AccountRevalidateDto {
            account_id: account_id.to_string(),
            status: next_status.as_str().to_owned(),
            imap_ok: false,
            error: Some(format!("Exchange EWS 探测失败：{error}")),
        });
    }

    crate::ews_sync::ensure_exchange_server_config(store, account, &endpoint, &username)?;
    crate::ews_sync::seed_exchange_folders_if_needed(store, account_id)?;
    store
        .update_account_status(account_id, AccountStatus::Active)
        .map_err(|error| error.to_string())?;
    Ok(AccountRevalidateDto {
        account_id: account_id.to_string(),
        status: "active".to_owned(),
        imap_ok: true,
        error: None,
    })
}
