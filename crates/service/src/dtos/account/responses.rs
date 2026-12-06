use super::*;

/// 账户准备添加数据。
#[derive(Debug, Serialize)]
pub struct AccountPrepareAddDto {
    /// 账户标识。
    pub account_id: String,
    /// 本次请求是否新建了待授权账户。
    pub created: bool,
    /// 配置。
    pub config: AccountResolvedConfigDto,
}

/// 账户数据。
#[derive(Debug, Serialize)]
pub struct AccountDto {
    /// 账户标识。
    pub account_id: String,
    /// 邮件地址。
    pub email: String,
    /// 显示名称。
    pub display_name: String,
    /// 协议。
    pub protocol: String,
    /// 认证类型。
    pub auth_type: String,
    /// 状态。
    pub status: String,
    /// 是否策略只读。
    pub policy_read_only: bool,
    /// 仅收信。
    pub receive_only: bool,
}

/// 账户移除数据。
#[derive(Debug, Serialize)]
pub struct AccountRemoveDto {
    /// 账户标识。
    pub account_id: String,
    /// 已移除凭据。
    pub removed_credentials: Vec<String>,
    /// 已移除Blob引用列表。
    pub removed_blob_refs: usize,
}

/// 账户代理数据。
#[derive(Debug, Serialize)]
pub struct AccountProxyDto {
    /// 账户标识。
    pub account_id: String,
    /// 代理类型。
    pub proxy_kind: String,
    /// 主机。
    pub host: String,
    /// 端口。
    pub port: u16,
    /// 用户名。
    pub username: Option<String>,
    /// 是否包含密码。
    pub has_password: bool,
}

/// 签名数据。
#[derive(Debug, Serialize)]
pub struct SignatureDto {
    /// 签名标识。
    pub signature_id: String,
    /// 账户标识。
    pub account_id: String,
    /// 名称。
    pub name: String,
    /// 纯文本正文。
    pub text_body: String,
    /// HTML 正文。
    pub html_body: Option<String>,
}

/// 发信身份数据。
#[derive(Debug, Serialize)]
pub struct IdentityDto {
    /// 发信身份标识。
    pub identity_id: String,
    /// 账户标识。
    pub account_id: String,
    /// 显示名称。
    pub display_name: String,
    /// 回复地址显示名称。
    pub reply_to_display_name: Option<String>,
    /// 回复地址地址。
    pub reply_to_address: Option<String>,
    /// 签名标识。
    pub signature_id: Option<String>,
    /// 是否默认。
    pub is_default: bool,
}

/// 模板数据。
#[derive(Debug, Serialize)]
pub struct TemplateDto {
    /// 模板标识。
    pub template_id: String,
    /// 账户标识。
    pub account_id: String,
    /// 名称。
    pub name: String,
    /// 主题。
    pub subject: String,
    /// 纯文本正文。
    pub text_body: String,
    /// HTML 正文。
    pub html_body: Option<String>,
}

/// 模板渲染数据。
#[derive(Debug, Serialize)]
pub struct TemplateRenderDto {
    /// 主题。
    pub subject: String,
    /// 纯文本正文。
    pub text_body: String,
    /// HTML 正文。
    pub html_body: Option<String>,
    /// 未解析变量。
    pub unresolved_variables: Vec<String>,
}

/// 账户验证已准备数据。
#[derive(Debug, Serialize)]
pub struct AccountValidatePreparedDto {
    /// 账户标识。
    pub account_id: String,
    /// 是否IMAP 验证成功。
    pub imap_ok: bool,
    /// 是否SMTP 验证成功。
    pub smtp_ok: Option<bool>,
    /// 状态。
    pub status: String,
}

/// `OAuth开始数据`。
#[derive(Debug, Serialize)]
pub struct OAuthBeginDto {
    /// 服务商。
    pub provider: String,
    /// 本次授权实际使用的 `client_id`（含 Thunderbird 兼容回退），exchange 必须原样回传。
    pub client_id: String,
    /// 授权URL。
    pub authorization_url: String,
    /// 回调URL。
    pub redirect_url: String,
    /// 用于核验授权回调的 OAuth state 值。
    pub csrf_state: String,
    /// 兑换 OAuth 授权码时验证 PKCE 的原值。
    pub pkce_verifier: String,
}

/// `OAuth令牌写入数据`。
#[derive(Debug, Serialize)]
pub struct OAuthTokenWriteDto {
    /// 账户标识。
    pub account_id: String,
    /// 是否已保存访问令牌。
    pub access_token_stored: bool,
    /// 是否已保存刷新令牌。
    pub refresh_token_stored: bool,
    /// 到期在。
    pub expires_in: Option<u64>,
}

/// 账户已解决配置数据。
#[derive(Debug, Serialize)]
pub struct AccountResolvedConfigDto {
    /// 来源。
    pub source: String,
    /// 域名。
    pub domain: String,
    /// 协议。
    pub protocol: String,
    /// 认证提示。
    pub auth_hint: String,
    /// 判定出的 OAuth 提供方（`microsoft` / `google`）；密码登录时为 None。
    /// 前端不要再用域名硬猜：M365 自定义域、别名域都必须靠它进 OAuth 流程。
    pub oauth_provider: Option<String>,
    /// 凭据的界面名称。
    pub auth_secret_label: Option<String>,
    /// 认证帮助页的网址。
    pub auth_help_url: Option<String>,
    /// 收信。
    pub incoming: MailServerDto,
    /// 发信。
    pub outgoing: MailServerDto,
}

/// 邮件服务器数据。
#[derive(Debug, Serialize)]
pub struct MailServerDto {
    /// 主机。
    pub host: String,
    /// 端口。
    pub port: u16,
    /// 安全。
    pub security: String,
}

impl AccountResolvedConfigDto {
    pub(crate) fn from_resolution(resolution: AccountConfigResolution) -> Self {
        let oauth_provider =
            oauth_provider_for_resolution(resolution.source, &resolution.config).map(str::to_owned);
        Self {
            source: source_as_str(resolution.source).to_owned(),
            domain: resolution.config.domain,
            protocol: format!("{:?}", resolution.config.protocol),
            auth_hint: resolution.config.auth_hint,
            oauth_provider,
            auth_secret_label: resolution.config.auth_secret_label,
            auth_help_url: resolution.config.auth_help_url,
            incoming: MailServerDto::from_preset(resolution.config.incoming),
            outgoing: MailServerDto::from_preset(resolution.config.outgoing),
        }
    }
}

impl AccountDto {
    pub(crate) fn from_account(account: Account, config: &AppConfig) -> Self {
        let policy_read_only = config
            .account_policies
            .get(&account.email)
            .or_else(|| {
                config
                    .account_policies
                    .get(&account.email.to_ascii_lowercase())
            })
            .is_some_and(|policy| policy.read_only && !policy.allow_write_tests);
        Self {
            account_id: account.id.to_string(),
            email: account.email,
            display_name: account.display_name,
            protocol: format!("{:?}", account.protocol),
            auth_type: auth_type_as_str(account.auth_type).to_owned(),
            status: account_status_as_str(account.status).to_owned(),
            policy_read_only,
            receive_only: false,
        }
    }
}

impl AccountProxyDto {
    pub(crate) fn from_config(config: AccountProxyConfig, has_password: bool) -> Self {
        Self {
            account_id: config.account_id.to_string(),
            proxy_kind: config.kind.as_str().to_owned(),
            host: config.host,
            port: config.port,
            username: config.username,
            has_password,
        }
    }
}

impl IdentityDto {
    pub(crate) fn from_identity(identity: Identity) -> Self {
        let (reply_to_display_name, reply_to_address) =
            identity.reply_to.map_or((None, None), |email| {
                (email.display_name, Some(email.address))
            });
        Self {
            identity_id: identity.id.to_string(),
            account_id: identity.account_id.to_string(),
            display_name: identity.display_name,
            reply_to_display_name,
            reply_to_address,
            signature_id: identity.signature_id.map(|id| id.to_string()),
            is_default: identity.is_default,
        }
    }
}

impl SignatureDto {
    pub(crate) fn from_signature(signature: Signature) -> Self {
        Self {
            signature_id: signature.id.to_string(),
            account_id: signature.account_id.to_string(),
            name: signature.name,
            text_body: signature.text_body,
            html_body: signature.html_body,
        }
    }
}

impl TemplateDto {
    pub(crate) fn from_template(template: MailTemplate) -> Self {
        Self {
            template_id: template.id.to_string(),
            account_id: template.account_id.to_string(),
            name: template.name,
            subject: template.subject,
            text_body: template.text_body,
            html_body: template.html_body,
        }
    }
}

impl MailServerDto {
    pub(crate) fn from_preset(preset: MailServerPreset) -> Self {
        Self {
            host: preset.host,
            port: preset.port,
            security: match preset.security {
                SocketSecurity::Ssl => "ssl".to_owned(),
                SocketSecurity::Starttls => "starttls".to_owned(),
            },
        }
    }
}
