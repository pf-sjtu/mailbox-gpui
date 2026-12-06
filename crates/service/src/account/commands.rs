use super::*;

/// 列出账户。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回错误字符串。
pub async fn account_list() -> Result<Vec<AccountDto>, String> {
    let config = AppConfig::load_default().unwrap_or_default();
    crate::database::service()
        .map_err(|error| error.to_string())?
        .read(move |store| {
            store
                .list_accounts()?
                .into_iter()
                .map(|account| {
                    let receive_only = store.is_account_receive_only(account.id)?;
                    let mut dto = AccountDto::from_account(account, &config);
                    dto.receive_only = receive_only;
                    Ok(dto)
                })
                .collect()
        })
        .await
        .map_err(|error| error.to_string())
}

/// 账户更新资料。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回错误字符串。
pub fn account_update_profile(
    request: AccountUpdateProfileRequestDto,
) -> Result<AccountDto, String> {
    let account_id = Uuid::parse_str(&request.account_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let _onboarding = super::journal_io::guard();
    super::journal_io::require_clear(&paths, account_id)?;
    let store = open_mailbox_store_for_command(&paths)?;
    let current = store
        .account_by_id(account_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("account not found: {account_id}"))?;
    let auth_type = request
        .auth_type
        .as_deref()
        .map(|value| parse_auth_type(Some(value)))
        .transpose()?
        .unwrap_or(current.auth_type);
    store
        .update_account_profile(account_id, &request.display_name, auth_type)
        .map_err(|error| error.to_string())?;
    let mut updated = current;
    updated.display_name = request.display_name;
    updated.auth_type = auth_type;
    let config = AppConfig::load_default().unwrap_or_default();
    Ok(AccountDto::from_account(updated, &config))
}

/// 更新账户状态。
///
/// # Errors
///
/// 读写配置或验证请求失败时返回错误字符串。
pub fn account_set_status(request: AccountSetStatusRequestDto) -> Result<AccountDto, String> {
    let AccountSetStatusRequestDto { account_id, status } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let status = parse_account_status(&status)?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let _onboarding = super::journal_io::guard();
    super::journal_io::require_clear(&paths, account_id)?;
    let store = open_mailbox_store_for_command(&paths)?;
    if store
        .account_status(account_id)
        .map_err(|error| error.to_string())?
        == AccountStatus::PendingCleanup
    {
        return Err("ACCOUNT_PENDING_CLEANUP: 账户正在删除".to_owned());
    }
    store
        .update_account_status(account_id, status)
        .map_err(|error| error.to_string())?;
    if status == AccountStatus::Disabled {
        crate::runtime::idle::stop_account(account_id);
    }
    let account = store
        .account_by_id(account_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| format!("account not found: {account_id}"))?;
    let config = AppConfig::load_default().unwrap_or_default();
    let mut dto = AccountDto::from_account(account, &config);
    dto.receive_only = store
        .is_account_receive_only(account_id)
        .map_err(|error| error.to_string())?;
    Ok(dto)
}

/// 侧栏账户重排：按传入顺序写 `sort_order`；未知/缺失 id 跳过。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn account_reorder(request: AccountReorderRequestDto) -> Result<(), String> {
    let ordered_ids = request
        .account_ids
        .into_iter()
        .filter_map(|raw| Uuid::parse_str(&raw).ok())
        .collect::<Vec<_>>();
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .reorder_accounts(&ordered_ids)
        .map_err(|error| error.to_string())
}

/// 移除账户。
///
/// # Errors
///
/// 应用锁定、请求校验失败或底层服务操作失败时返回错误字符串。
pub async fn account_remove(request: AccountRemoveRequestDto) -> Result<AccountRemoveDto, String> {
    let AccountRemoveRequestDto { account_id } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    require_app_unlocked()?;
    crate::runtime::idle::stop_account(account_id);
    let background = crate::runtime::acquire_account(account_id).await?;
    let foreground = crate::runtime::acquire_account_foreground(account_id).await?;
    crate::runtime::idle::stop_account(account_id);
    crate::platform::spawn_blocking(move || {
        let (_background, _foreground) = (background, foreground);
        let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
        let store = open_mailbox_store_for_command(&paths)?;
        remove_account_with_store(&store, &paths, &AppSecretStore, account_id)
    })
    .await
    .map_err(|error| error.to_string())?
}
