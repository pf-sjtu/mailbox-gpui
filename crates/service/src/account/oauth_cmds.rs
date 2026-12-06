use super::*;

/// `发起授权OAuth`。
///
/// # Errors
///
/// 授权参数无效、令牌请求失败或本地凭据保存失败时返回错误字符串。
pub fn oauth_begin_auth(request: OAuthBeginRequestDto) -> Result<OAuthBeginDto, String> {
    crate::network_policy::require_network_access_str()?;
    let OAuthBeginRequestDto {
        provider,
        client_id,
        redirect_port,
    } = request;
    let provider = parse_oauth_provider(&provider)?;
    let client_id = resolve_oauth_client_id(provider, client_id.as_deref())?;
    let authorization = build_oauth_authorization_url(provider, &client_id, redirect_port)
        .map_err(|error| error.to_string())?;

    Ok(OAuthBeginDto {
        provider: oauth_provider_as_str(provider).to_owned(),
        client_id,
        authorization_url: authorization.authorization_url,
        redirect_url: authorization.redirect_url,
        csrf_state: authorization.csrf_state,
        pkce_verifier: authorization.pkce_verifier,
    })
}

/// `兑换授权码OAuth`。
///
/// # Errors
///
/// 授权参数无效、令牌请求失败或本地凭据保存失败时返回错误字符串。
pub async fn oauth_exchange_code(
    request: OAuthExchangeCodeRequestDto,
) -> Result<OAuthTokenWriteDto, String> {
    crate::network_policy::require_network_access_str()?;
    require_app_unlocked()?;
    let account_id = Uuid::parse_str(&request.account_id).map_err(|error| error.to_string())?;
    let _foreground = crate::runtime::acquire_foreground(account_id).await?;
    ensure_oauth_account_available(account_id)?;
    let provider = parse_oauth_provider(&request.provider)?;
    // 优先 begin 会话 client_id；Microsoft 缺省时服务端再落 Thunderbird 公共客户端，
    // 避免前端漏传导致 Azure AADSTS900144。
    let client_id = resolve_oauth_client_id(provider, request.client_id.as_deref())?;
    if client_id.trim().is_empty() {
        return Err("OAuth client_id 为空，无法换取 token。".to_owned());
    }
    let code = request.code.trim();
    if code.is_empty() {
        return Err("授权 code 为空，请粘贴浏览器完整回调地址。".to_owned());
    }
    let redirect_url = request.redirect_url.trim();
    if redirect_url.is_empty() {
        return Err("redirect_url 为空，请重新点击「在浏览器中授权」。".to_owned());
    }
    let intent = begin_oauth_onboarding(account_id)?;
    let result = exchange_oauth_code(
        provider,
        client_id.trim(),
        redirect_url,
        code,
        request.pkce_verifier.trim(),
        Duration::from_secs(30),
    )
    .await;
    finish_oauth_attempt(account_id, intent, result)
}

fn ensure_oauth_account_available(account_id: Uuid) -> Result<(), String> {
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let store = open_mailbox_store_for_command(&paths)?;
    let status = store
        .account_status(account_id)
        .map_err(|error| error.to_string())?;
    if status == AccountStatus::PendingCleanup {
        return Err("ACCOUNT_PENDING_CLEANUP: 账户正在删除".to_owned());
    }
    Ok(())
}

/// `刷新访问令牌OAuth`。
///
/// # Errors
///
/// 授权参数无效、令牌请求失败或本地凭据保存失败时返回错误字符串。
pub async fn oauth_refresh_access(
    request: OAuthRefreshRequestDto,
) -> Result<OAuthTokenWriteDto, String> {
    crate::network_policy::require_network_access_str()?;
    require_app_unlocked()?;
    let account_id = Uuid::parse_str(&request.account_id).map_err(|error| error.to_string())?;
    let _foreground = crate::runtime::acquire_foreground(account_id).await?;
    let provider = parse_oauth_provider(&request.provider)?;
    let client_id = resolve_oauth_client_id(provider, request.client_id.as_deref())?;
    let (intent, refresh) = begin_oauth_refresh(account_id, provider)?;
    let result = refresh_oauth_token(provider, &client_id, &refresh, Duration::from_secs(30)).await;
    finish_oauth_attempt(account_id, intent, result)
}

fn finish_oauth_attempt(
    account: Uuid,
    intent: Uuid,
    result: mailbox_core::AppResult<mailbox_core::OAuthTokenSet>,
) -> Result<OAuthTokenWriteDto, String> {
    match result {
        Ok(tokens) => finish_oauth_onboarding(account, intent, tokens),
        Err(error) => {
            settle_oauth_failure(account, intent, &error)?;
            Err(error.to_string())
        }
    }
}
