use super::*;

/// 账户协议类型。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProtocolKind {
    /// IMAP 收信 + SMTP 发信。
    ImapSmtp,
    /// POP3 收信 + SMTP 发信。
    Pop3Smtp,
    /// JMAP。
    Jmap,
    /// Microsoft Graph / Exchange。
    Exchange,
    /// `cloudflare_temp_email` HTTP 后端。
    TempEmail,
}

/// 鉴权方式。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AuthType {
    /// 密码。
    Password,
    /// `OAuth2`。
    OAuth2,
    /// 服务商授权码。
    AppPassword,
}

/// 账户状态。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AccountStatus {
    /// 正常启用。
    Active,
    /// 用户停用。
    Disabled,
    /// 需要重新鉴权。
    NeedsAuth,
    /// 错误态。
    Error,
    /// 删除中断后的待清理状态。
    PendingCleanup,
}

impl AccountStatus {
    /// 稳定数据库 / API 表示（`snake_case`）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Disabled => "disabled",
            Self::NeedsAuth => "needs_auth",
            Self::Error => "error",
            Self::PendingCleanup => "pending_cleanup",
        }
    }
}

/// keyring target 的凭据种类。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CredentialKind {
    /// IMAP/POP3 密码或授权码。
    ImapPassword,
    /// SMTP 密码或授权码。
    SmtpPassword,
    /// OAuth refresh token。
    OAuthRefresh,
    /// OAuth 刷新结果未知时拦截原令牌的指纹。
    OAuthRefreshBlock,
    /// OAuth access token。
    OAuthAccess,
    /// 数据库主口令。
    DbPassphrase,
    /// 应用锁定口令。
    AppLock,
    /// LLM API key。
    LlmApiKey,
    /// `cloudflare_temp_email` 地址级 JWT。
    TempEmailJwt,
    /// `cloudflare_temp_email` 服务级 admin 口令（app-level，nil UUID target）。
    TempEmailAdminPassword,
    /// 账户代理密码。
    ProxyPassword,
    /// 本地脱敏服务 Bearer token（app-level，nil UUID target）。
    DeidToken,
    /// Jev（System One）判定网关 API key（app-level，nil UUID target）。
    JevApiKey,
}

impl CredentialKind {
    /// 返回 keyring target 中使用的稳定片段。
    #[must_use]
    pub const fn as_target_part(self) -> &'static str {
        match self {
            Self::ImapPassword => "imap_password",
            Self::SmtpPassword => "smtp_password",
            Self::OAuthRefresh => "oauth_refresh",
            Self::OAuthRefreshBlock => "oauth_refresh_block",
            Self::OAuthAccess => "oauth_access",
            Self::DbPassphrase => "db_passphrase",
            Self::AppLock => "app_lock",
            Self::LlmApiKey => "llm_api_key",
            Self::TempEmailJwt => "temp_email_jwt",
            Self::TempEmailAdminPassword => "temp_email_admin_password",
            Self::ProxyPassword => "proxy_password",
            Self::DeidToken => "deid_token",
            Self::JevApiKey => "jev_api_key",
        }
    }
}

/// 账户实体。敏感凭据只保存 keyring target 引用。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Account {
    /// 账户 ID。
    pub id: AccountId,
    /// 主邮箱地址。
    pub email: String,
    /// 展示名。
    pub display_name: String,
    /// 协议类型。
    pub protocol: ProtocolKind,
    /// 鉴权方式。
    pub auth_type: AuthType,
    /// 账户状态。
    pub status: AccountStatus,
}

/// 账户非敏感服务器配置。凭据只保存 keyring target 引用，不进入该结构。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccountServerConfig {
    /// 所属账户。
    pub account_id: AccountId,
    /// 配置来源，如 `builtin_provider` / `manual_override`。
    pub source: String,
    /// 匹配域名。
    pub domain: String,
    /// 收信服务器。
    pub incoming: MailServerPreset,
    /// 发信服务器。
    pub outgoing: MailServerPreset,
    /// 鉴权提示。
    pub auth_hint: String,
    /// 收信协议登录用户名；为空时默认使用账户邮箱。
    pub incoming_username: Option<String>,
    /// 发信协议登录用户名；为空时默认使用账户邮箱。
    pub outgoing_username: Option<String>,
}

/// 账户级代理类型。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProxyKind {
    /// HTTP/HTTPS 代理。
    Http,
    /// SOCKS5 代理。
    Socks5,
}

impl ProxyKind {
    /// 稳定小写字符串，用于本地持久化和前端 DTO。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Socks5 => "socks5",
        }
    }

    /// 从稳定字符串解析代理类型。
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "http" | "https" => Some(Self::Http),
            "socks5" | "socks" => Some(Self::Socks5),
            _ => None,
        }
    }
}

/// 账户级代理配置。密码只保存到 keyring，本结构不含明文密码。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AccountProxyConfig {
    /// 所属账户。
    pub account_id: AccountId,
    /// 代理类型。
    pub kind: ProxyKind,
    /// 代理主机。
    pub host: String,
    /// 代理端口。
    pub port: u16,
    /// 可选用户名；密码经 `CredentialKind::ProxyPassword` 入 keyring。
    pub username: Option<String>,
}

impl AccountProxyConfig {
    /// 构造代理 URL（`http://` 或 `socks5://`），按需嵌入凭据。
    ///
    /// `password` 由调用方从 keyring 读取后传入；用户名/密码做百分号转义。
    #[must_use]
    pub fn proxy_url(&self, password: Option<&str>) -> String {
        let scheme = match self.kind {
            ProxyKind::Http => "http",
            ProxyKind::Socks5 => "socks5",
        };
        let host = self.host.trim();
        let auth = match (self.username.as_deref(), password) {
            (Some(user), Some(pass)) if !user.is_empty() => {
                format!(
                    "{}:{}@",
                    percent_encode_userinfo(user),
                    percent_encode_userinfo(pass)
                )
            }
            (Some(user), None) if !user.is_empty() => {
                format!("{}@", percent_encode_userinfo(user))
            }
            _ => String::new(),
        };
        format!("{scheme}://{auth}{host}:{}", self.port)
    }
}

/// 对代理 userinfo 中的保留字符做最小百分号转义（`@ : / % 空白`）。
pub(crate) fn percent_encode_userinfo(value: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        // 仅 unreserved(ASCII 字母数字 + - . _ ~) 直接保留；其余一律按字节 %XX，
        // 含所有 >=0x80 的 UTF-8 字节——绝不能 `byte as char`，否则多字节字符被损坏。
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

impl AccountServerConfig {
    /// 从一键配置解析结果构造账户服务器配置。
    #[must_use]
    pub fn from_resolved(
        account_id: AccountId,
        source: impl Into<String>,
        resolved: ResolvedMailProviderConfig,
    ) -> Self {
        Self {
            account_id,
            source: source.into(),
            domain: resolved.domain,
            incoming: resolved.incoming,
            outgoing: resolved.outgoing,
            auth_hint: resolved.auth_hint,
            incoming_username: None,
            outgoing_username: None,
        }
    }
}

/// 账户内发信身份。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Identity {
    /// 身份 ID。
    pub id: IdentityId,
    /// 所属账户。
    pub account_id: AccountId,
    /// 发信显示名。
    pub display_name: String,
    /// Reply-To。
    pub reply_to: Option<EmailAddress>,
    /// 默认签名。
    pub signature_id: Option<SignatureId>,
    /// 是否默认身份。
    pub is_default: bool,
}

/// 发信签名。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Signature {
    /// 签名 ID。
    pub id: SignatureId,
    /// 所属账户。
    pub account_id: AccountId,
    /// 签名名称。
    pub name: String,
    /// 纯文本签名。
    pub text_body: String,
    /// 可选 HTML 签名。
    pub html_body: Option<String>,
}

/// 邮件模板。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MailTemplate {
    /// 模板 ID。
    pub id: MailTemplateId,
    /// 所属账户。
    pub account_id: AccountId,
    /// 模板名称。
    pub name: String,
    /// 主题模板。
    pub subject: String,
    /// 纯文本正文模板。
    pub text_body: String,
    /// 可选 HTML 正文模板。
    pub html_body: Option<String>,
}

/// 收到已读回执请求时的隐私策略。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum ReadReceiptResponsePolicy {
    /// 每次询问用户，默认策略。
    #[default]
    AskEveryTime,
    /// 始终发送回执。
    AlwaysSend,
    /// 始终不发送回执。
    NeverSend,
}
