use super::*;

/// 当前支持的 OAuth provider。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OAuthProvider {
    /// Google `OAuth2`。
    Google,
    /// Microsoft identity platform。
    Microsoft,
}

/// OAuth 授权发起结果。`pkce_verifier` 和 `csrf_state` 必须仅临时保存。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OAuthAuthorizationRequest {
    /// 用户需要打开的授权 URL。
    pub authorization_url: String,
    /// 本地回环 redirect URL。
    pub redirect_url: String,
    /// CSRF state，回调时必须逐字节比对。
    pub csrf_state: String,
    /// PKCE verifier，交换 token 时使用，不得落入日志。
    pub pkce_verifier: String,
}

/// OAuth token 响应。调用方负责把敏感 token 写入 keyring。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OAuthTokenSet {
    /// access token。
    pub access_token: String,
    /// refresh token，部分 refresh 响应可能不返回新值。
    pub refresh_token: Option<String>,
    /// token 类型，通常为 `Bearer`。
    pub token_type: Option<String>,
    /// 过期秒数。
    pub expires_in: Option<u64>,
    /// provider 返回的 scope 字符串。
    pub scope: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct TokenResponse {
    #[serde(default)]
    pub(crate) access_token: TokenField,
    #[serde(default)]
    pub(crate) refresh_token: TokenField,
    pub(crate) token_type: Option<String>,
    pub(crate) expires_in: Option<u64>,
    pub(crate) scope: Option<String>,
    pub(crate) error: Option<String>,
}

// 拒绝回执必须没有令牌字段；显式 null 也与纯错误回执不同。
#[derive(Default)]
pub(crate) enum TokenField {
    #[default]
    Absent,
    Present(Option<String>),
}

impl TokenField {
    pub(crate) fn into_value(self) -> Option<String> {
        match self {
            Self::Absent => None,
            Self::Present(value) => value,
        }
    }
}

impl<'de> Deserialize<'de> for TokenField {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Option::<String>::deserialize(deserializer).map(Self::Present)
    }
}

pub(crate) struct OAuthEndpoint {
    pub(crate) authorization_url: &'static str,
    pub(crate) token_url: &'static str,
    pub(crate) scopes: &'static [&'static str],
}

/// Mozilla Thunderbird 登记的 Microsoft 公共客户端 ID（开源客户端兼容用）。
///
/// 源码声明「勿抄作自有产品」；此处仅在用户无法自建 Azure 应用时作 **可选回退**，
/// 同意屏幕将显示为 Thunderbird。生产环境仍应配置自有 `oauth.microsoft_client_id`。
pub const THUNDERBIRD_MICROSOFT_OAUTH_CLIENT_ID: &str = "9e5f94bc-e8a4-4e73-b8be-63364c29d753";

/// Mozilla Thunderbird 登记的 Google 桌面客户端 ID（开源客户端兼容回退）。
///
/// 见 `comm-central/mailnews/base/src/OAuth2Providers.sys.mjs`（`accounts.google.com`）。
/// 当 `oauth.google_client_id` 未配置时回退使用，同意屏幕显示为 Mozilla Thunderbird Email。
pub const THUNDERBIRD_GOOGLE_OAUTH_CLIENT_ID: &str =
    "406964657835-aq8lmia8j95dhl1a2bvharmfk3t1hgqj.apps.googleusercontent.com";
