use super::response::{is_json_response, parse_token_response};
use super::*;

/// 构造 Authorization Code 授权 URL。
///
/// - Google：Authorization Code + PKCE（S256）
/// - Microsoft：对齐桌面 Thunderbird——**不使用 PKCE**（其 Azure 应用登记未开 PKCE），
///   `redirect_uri=https://localhost`（Thunderbird 公共客户端登记值，必须精确匹配），
///   scope 为 IMAP/SMTP XOAUTH2；自建 Azure 应用回退 `http://localhost:<port>` loopback。
///
/// # Errors
///
/// 当 client id 为空、redirect 端口为 0 或 URL 组装失败时返回校验错误。
pub fn build_oauth_authorization_url(
    provider: OAuthProvider,
    client_id: &str,
    redirect_port: u16,
) -> AppResult<OAuthAuthorizationRequest> {
    let client_id = client_id.trim();
    if client_id.is_empty() {
        return Err(AppError::validation(
            "OAUTH_CLIENT_ID_REQUIRED",
            "OAuth client id is required",
        ));
    }
    if redirect_port == 0 {
        return Err(AppError::validation(
            "OAUTH_REDIRECT_PORT_REQUIRED",
            "OAuth redirect port must be non-zero",
        ));
    }

    let redirect_url = oauth_redirect_url(provider, client_id, redirect_port);
    let csrf_state = CsrfToken::new_random().secret().to_owned();
    let use_pkce = matches!(provider, OAuthProvider::Google);
    let (pkce_challenge, pkce_verifier) = if use_pkce {
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        (
            Some(challenge.as_str().to_owned()),
            verifier.secret().to_owned(),
        )
    } else {
        // Microsoft/Thunderbird 路径：pkce_verifier 占位空串，exchange 时不发送 code_verifier
        (None, String::new())
    };

    // 手动拼 query，保证 client_id 一定在 URL 中（避免中间层漏参）
    let mut url = endpoint(provider).authorization_url.to_owned();
    url.push_str("?client_id=");
    url.push_str(&form_encode(client_id));
    push_query(&mut url, "response_type", "code");
    push_query(&mut url, "redirect_uri", &redirect_url);
    push_query(&mut url, "scope", &scope_string(provider));
    push_query(&mut url, "state", &csrf_state);
    push_query(&mut url, "response_mode", "query");
    if let Some(challenge) = pkce_challenge.as_deref() {
        push_query(&mut url, "code_challenge", challenge);
        push_query(&mut url, "code_challenge_method", "S256");
    }
    if matches!(provider, OAuthProvider::Google) {
        push_query(&mut url, "access_type", "offline");
        push_query(&mut url, "prompt", "consent");
    }

    debug_assert!(
        url.contains("client_id=") && !url.contains("client_id=&"),
        "authorize URL must contain non-empty client_id"
    );

    Ok(OAuthAuthorizationRequest {
        authorization_url: url,
        redirect_url,
        csrf_state,
        pkce_verifier,
    })
}

/// 构造 provider 兼容的 redirect URI。
///
/// Microsoft + Thunderbird 公共客户端：必须精确匹配其 Azure 登记的 `https://localhost`
/// （无端口、https scheme；发送 `http://localhost:<port>` 会报 AADSTS50011）。
/// 自建 Azure 应用默认用 `http://localhost:<port>`——Azure 对 http loopback 忽略端口。
/// Google 仍用 `127.0.0.1` + path，与既有注册习惯一致。
#[must_use]
pub fn oauth_redirect_url(provider: OAuthProvider, client_id: &str, redirect_port: u16) -> String {
    match provider {
        OAuthProvider::Microsoft => {
            if client_id
                .trim()
                .eq_ignore_ascii_case(THUNDERBIRD_MICROSOFT_OAUTH_CLIENT_ID)
            {
                "https://localhost".to_owned()
            } else {
                format!("http://localhost:{redirect_port}")
            }
        }
        OAuthProvider::Google => {
            format!("http://127.0.0.1:{redirect_port}/oauth/callback")
        }
    }
}

fn oauth_client_secret(provider: OAuthProvider, client_id: &str) -> AppResult<Option<String>> {
    if provider != OAuthProvider::Google {
        return Ok(None);
    }
    let secret = std::env::var("MAILBOX_GOOGLE_OAUTH_CLIENT_SECRET")
        .ok()
        .filter(|value| !value.trim().is_empty());
    if secret.is_none() && client_id.eq_ignore_ascii_case(THUNDERBIRD_GOOGLE_OAUTH_CLIENT_ID) {
        return Err(AppError::validation(
            "OAUTH_GOOGLE_CLIENT_SECRET_REQUIRED",
            "Set MAILBOX_GOOGLE_OAUTH_CLIENT_SECRET for the configured Google desktop OAuth client",
        ));
    }
    Ok(secret)
}

/// 用 authorization code + PKCE verifier 换取 token。
///
/// # Errors
///
/// 当 HTTP 请求失败、provider 返回错误或响应缺少 access token 时返回错误。
pub async fn exchange_oauth_code(
    provider: OAuthProvider,
    client_id: &str,
    redirect_url: &str,
    code: &str,
    pkce_verifier: &str,
    timeout: Duration,
) -> AppResult<OAuthTokenSet> {
    let client_id = client_id.trim();
    let redirect_url = redirect_url.trim();
    let code = code.trim();
    if client_id.is_empty() {
        return Err(AppError::validation(
            "OAUTH_CLIENT_ID_REQUIRED",
            "OAuth client id is required for token exchange",
        ));
    }
    if code.is_empty() {
        return Err(AppError::validation(
            "OAUTH_CODE_REQUIRED",
            "authorization code is required",
        ));
    }
    // 对齐 Thunderbird OAuth2.requestAccessToken（authorization_code）：
    //   client_id, [client_secret], grant_type, code, redirect_uri
    //   仅 usePKCE 时附加 code_verifier；**不**在 token 请求里带 scope。
    // 见 mozilla/releases-comm-central mailnews/base/src/OAuth2.sys.mjs
    let mut pairs: Vec<(&str, String)> = vec![("client_id", client_id.to_owned())];
    if let Some(secret) = oauth_client_secret(provider, client_id)? {
        pairs.push(("client_secret", secret));
    }
    pairs.extend([
        ("grant_type", "authorization_code".to_owned()),
        ("code", code.to_owned()),
        ("redirect_uri", redirect_url.to_owned()),
    ]);
    let verifier = pkce_verifier.trim();
    if matches!(provider, OAuthProvider::Google) && !verifier.is_empty() {
        pairs.push(("code_verifier", verifier.to_owned()));
    }
    let refs: Vec<(&str, &str)> = pairs.iter().map(|(k, v)| (*k, v.as_str())).collect();
    token_request(endpoint(provider).token_url, &refs, timeout).await
}

/// 用 refresh token 换取新的 access token。
///
/// # Errors
///
/// 当 HTTP 请求失败、provider 返回错误或响应缺少 access token 时返回错误。
pub async fn refresh_oauth_token(
    provider: OAuthProvider,
    client_id: &str,
    refresh_token: &str,
    timeout: Duration,
) -> AppResult<OAuthTokenSet> {
    let client_id = client_id.trim();
    if client_id.is_empty() {
        return Err(AppError::validation(
            "OAUTH_CLIENT_ID_REQUIRED",
            "OAuth client id is required for refresh",
        ));
    }
    let mut pairs: Vec<(&str, &str)> = vec![("client_id", client_id)];
    let secret = oauth_client_secret(provider, client_id)?;
    if let Some(secret) = secret.as_deref() {
        pairs.push(("client_secret", secret));
    }
    pairs.extend([
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
    ]);
    token_request(endpoint(provider).token_url, &pairs, timeout).await
}

/// 构造 XOAUTH2 SASL 初始响应明文。
#[must_use]
pub fn xoauth2_initial_response(username: &str, access_token: &str) -> String {
    format!("user={username}\x01auth=Bearer {access_token}\x01\x01")
}

/// 构造 base64 编码后的 XOAUTH2 SASL 初始响应。
#[must_use]
pub fn xoauth2_initial_response_base64(username: &str, access_token: &str) -> String {
    BASE64.encode(xoauth2_initial_response(username, access_token))
}

/// 构造 `application/x-www-form-urlencoded` body（显式字符串，避免 `.form()` 序列化歧义）。
#[must_use]
pub fn build_token_form_body(form: &[(&str, &str)]) -> String {
    form.iter()
        .map(|(k, v)| format!("{}={}", form_encode(k), form_encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

pub(crate) async fn token_request(
    token_url: &str,
    form: &[(&str, &str)],
    timeout: Duration,
) -> AppResult<OAuthTokenSet> {
    // 防御：Azure AADSTS900144 = body 缺 client_id
    let client_id_value = form
        .iter()
        .find(|(k, _)| *k == "client_id")
        .map_or("", |(_, v)| *v);
    if client_id_value.trim().is_empty() {
        return Err(AppError::validation(
            "OAUTH_CLIENT_ID_REQUIRED",
            "OAuth token request missing non-empty client_id",
        ));
    }
    let body = build_token_form_body(form);
    if !body.contains("client_id=") {
        return Err(AppError::validation(
            "OAUTH_CLIENT_ID_REQUIRED",
            "OAuth token form body failed to include client_id",
        ));
    }
    let builder = reqwest::Client::builder()
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never());
    // 回环单测不得继承系统代理；生产请求仍保留既有代理行为。
    #[cfg(test)]
    let builder = builder.no_proxy();
    let client = builder.build().map_err(|_| {
        oauth_network_error(
            "OAUTH_CLIENT_BUILD_FAILED",
            "Could not initialize the OAuth HTTP client",
        )
    })?;
    // 显式 Content-Type + body，避免 serde 把 &[(&str,&str)] 序列化成非 form 形态
    let response = client
        .post(token_url)
        .header(
            "Content-Type",
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
        .header("Accept", "application/json")
        .body(body)
        .send()
        .await
        .map_err(|error| super::dispatch::classify_request_failure(&error))?;
    let status = response.status();
    let authoritative_json =
        response.url().as_str() == token_url && is_json_response(response.headers());
    let body = response.bytes().await.map_err(|_| {
        oauth_network_error(
            "OAUTH_TOKEN_BODY_FAILED",
            "OAuth token response body was incomplete",
        )
    })?;
    parse_token_response(status, authoritative_json, &body)
}

pub(crate) fn endpoint(provider: OAuthProvider) -> OAuthEndpoint {
    match provider {
        OAuthProvider::Google => OAuthEndpoint {
            authorization_url: "https://accounts.google.com/o/oauth2/v2/auth",
            token_url: "https://oauth2.googleapis.com/token",
            scopes: &["https://mail.google.com/", "openid", "email", "profile"],
        },
        // 与桌面 Thunderbird MICROSOFT_SCOPES 对齐（OAuth2Providers.sys.mjs）：
        //   imap + smtp + extra=offline_access
        // Graph scope 的 token 不能用于 IMAP XOAUTH2。
        OAuthProvider::Microsoft => OAuthEndpoint {
            authorization_url: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
            token_url: "https://login.microsoftonline.com/common/oauth2/v2.0/token",
            scopes: &[
                "https://outlook.office.com/IMAP.AccessAsUser.All",
                "https://outlook.office.com/SMTP.Send",
                "offline_access",
            ],
        },
    }
}

pub(crate) fn scope_string(provider: OAuthProvider) -> String {
    endpoint(provider)
        .scopes
        .iter()
        .map(|scope| Scope::new((*scope).to_owned()).to_string())
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn push_query(url: &mut String, key: &str, value: &str) {
    url.push('&');
    url.push_str(key);
    url.push('=');
    url.push_str(&form_encode(value));
}

pub(crate) fn form_encode(value: &str) -> String {
    urlencoding::encode(value).into_owned()
}

pub(crate) fn oauth_network_error(code: &str, message: &str) -> AppError {
    AppError::Network {
        code: code.to_owned(),
        message: message.to_owned(),
        retryable: true,
    }
}
