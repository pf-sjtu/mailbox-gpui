use super::*;

/// 读取账户代理。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn account_proxy_get(
    request: AccountProxyGetRequestDto,
) -> Result<Option<AccountProxyDto>, String> {
    let AccountProxyGetRequestDto { account_id } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let Some(config) = store
        .account_proxy_config(account_id)
        .map_err(|error| error.to_string())?
    else {
        return Ok(None);
    };
    let secrets = AppSecretStore;
    let has_password = secrets
        .get_secret(&CredentialTarget::new(
            account_id,
            CredentialKind::ProxyPassword,
        ))
        .map_err(|error| error.to_string())?
        .is_some();
    Ok(Some(AccountProxyDto::from_config(config, has_password)))
}

/// 设置账户代理。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn account_proxy_set(request: AccountProxySetRequestDto) -> Result<AccountProxyDto, String> {
    let (config, password) = request.into_config()?;
    validate_proxy_config(&config)?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let secrets = AppSecretStore;
    if let Some(password) = password.as_deref() {
        let target = CredentialTarget::new(config.account_id, CredentialKind::ProxyPassword);
        if password.is_empty() {
            secrets
                .delete_secret(&target)
                .map_err(|error| error.to_string())?;
        } else {
            secrets
                .set_secret(&target, password)
                .map_err(|error| error.to_string())?;
        }
    }
    store
        .upsert_account_proxy_config(&config)
        .map_err(|error| error.to_string())?;
    let has_password = secrets
        .get_secret(&CredentialTarget::new(
            config.account_id,
            CredentialKind::ProxyPassword,
        ))
        .map_err(|error| error.to_string())?
        .is_some();
    Ok(AccountProxyDto::from_config(config, has_password))
}

/// 清除账户代理。
///
/// # Errors
///
/// 定位应用资料目录或执行本地操作失败时返回错误字符串。
pub fn account_proxy_clear(request: AccountProxyClearRequestDto) -> Result<(), String> {
    let AccountProxyClearRequestDto { account_id } = request;
    let account_id = Uuid::parse_str(&account_id).map_err(|error| error.to_string())?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    store
        .delete_account_proxy_config(account_id)
        .map_err(|error| error.to_string())?;
    AppSecretStore
        .delete_secret(&CredentialTarget::new(
            account_id,
            CredentialKind::ProxyPassword,
        ))
        .map_err(|error| error.to_string())?;
    Ok(())
}
