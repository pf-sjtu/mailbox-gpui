use super::*;

/// 账户配置请求参数。
#[derive(Debug, Deserialize)]
pub struct AccountConfigRequestDto {
    /// 邮件地址。
    pub email: String,
    /// 收信主机。
    pub incoming_host: Option<String>,
    /// 收信端口。
    pub incoming_port: Option<u16>,
    /// 收信安全。
    pub incoming_security: Option<String>,
    /// 发信主机。
    pub outgoing_host: Option<String>,
    /// 发信端口。
    pub outgoing_port: Option<u16>,
    /// 发信安全。
    pub outgoing_security: Option<String>,
}

/// 账户准备添加请求参数。
#[derive(Debug, Deserialize)]
pub struct AccountPrepareAddRequestDto {
    /// 邮件地址。
    pub email: String,
    /// 显示名称。
    pub display_name: Option<String>,
    /// 认证类型。
    pub auth_type: Option<String>,
    /// 收信主机。
    pub incoming_host: Option<String>,
    /// 收信端口。
    pub incoming_port: Option<u16>,
    /// 收信安全。
    pub incoming_security: Option<String>,
    /// 发信主机。
    pub outgoing_host: Option<String>,
    /// 发信端口。
    pub outgoing_port: Option<u16>,
    /// 发信安全。
    pub outgoing_security: Option<String>,
}

/// 账户更新资料请求参数。
#[derive(Debug, Deserialize)]
pub struct AccountUpdateProfileRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 显示名称。
    pub display_name: String,
    /// 认证类型。
    pub auth_type: Option<String>,
}

/// 账户设置状态请求参数。
#[derive(Debug, Deserialize)]
pub struct AccountSetStatusRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 状态。
    pub status: String,
}

/// 账户调整顺序请求参数。
#[derive(Debug, Deserialize)]
pub struct AccountReorderRequestDto {
    /// 期望的账户顺序（完整列表；未出现的账户保持原序排末尾）。
    pub account_ids: Vec<String>,
}

/// 账户移除请求参数。
#[derive(Debug, Deserialize)]
pub struct AccountRemoveRequestDto {
    /// 账户标识。
    pub account_id: String,
}

/// 账户代理读取请求参数。
#[derive(Debug, Deserialize)]
pub struct AccountProxyGetRequestDto {
    /// 账户标识。
    pub account_id: String,
}

/// 账户代理设置请求参数。
#[derive(Debug, Deserialize)]
pub struct AccountProxySetRequestDto {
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
    /// 密码。
    pub password: Option<String>,
}

/// 账户代理清除请求参数。
#[derive(Debug, Deserialize)]
pub struct AccountProxyClearRequestDto {
    /// 账户标识。
    pub account_id: String,
}

/// 发信身份新增或更新请求参数。
#[derive(Debug, Deserialize)]
pub struct IdentityUpsertRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 发信身份标识。
    pub identity_id: Option<String>,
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

/// 发信身份列表请求参数。
#[derive(Debug, Deserialize)]
pub struct IdentityListRequestDto {
    /// 账户标识。
    pub account_id: String,
}

/// 发信身份删除请求参数。
#[derive(Debug, Deserialize)]
pub struct IdentityDeleteRequestDto {
    /// 发信身份标识。
    pub identity_id: String,
}

/// 签名新增或更新请求参数。
#[derive(Debug, Deserialize)]
pub struct SignatureUpsertRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 签名标识。
    pub signature_id: Option<String>,
    /// 名称。
    pub name: String,
    /// 纯文本正文。
    pub text_body: String,
    /// HTML 正文。
    pub html_body: Option<String>,
}

/// 签名列表请求参数。
#[derive(Debug, Deserialize)]
pub struct SignatureListRequestDto {
    /// 账户标识。
    pub account_id: String,
}

/// 模板新增或更新请求参数。
#[derive(Debug, Deserialize)]
pub struct TemplateUpsertRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 模板标识。
    pub template_id: Option<String>,
    /// 名称。
    pub name: String,
    /// 主题。
    pub subject: String,
    /// 纯文本正文。
    pub text_body: String,
    /// HTML 正文。
    pub html_body: Option<String>,
}

/// 模板列表请求参数。
#[derive(Debug, Deserialize)]
pub struct TemplateListRequestDto {
    /// 账户标识。
    pub account_id: String,
}

/// 模板渲染请求参数。
#[derive(Debug, Deserialize)]
pub struct TemplateRenderRequestDto {
    /// 模板标识。
    pub template_id: String,
    /// 模板变量及其取值。
    pub variables: HashMap<String, String>,
}

/// 账户验证已准备请求参数。
#[derive(Debug, Deserialize)]
pub struct AccountValidatePreparedRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 用户名。
    pub username: String,
    /// SMTP用户名。
    pub smtp_username: Option<String>,
    /// IMAP凭据。
    pub imap_secret: String,
    /// SMTP凭据。
    pub smtp_secret: Option<String>,
    /// 是否验证SMTP。
    pub validate_smtp: Option<bool>,
}

/// `OAuth开始请求参数`。
#[derive(Debug, Deserialize)]
pub struct OAuthBeginRequestDto {
    /// 服务商。
    pub provider: String,
    /// OAuth 客户端标识。
    pub client_id: Option<String>,
    /// 回调端口。
    pub redirect_port: u16,
}

/// `OAuth兑换代码请求参数`。
#[derive(Debug, Deserialize)]
pub struct OAuthExchangeCodeRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 服务商。
    pub provider: String,
    /// OAuth 客户端标识。
    pub client_id: Option<String>,
    /// 回调URL。
    pub redirect_url: String,
    /// 代码。
    pub code: String,
    /// 兑换 OAuth 授权码时验证 PKCE 的原值。
    pub pkce_verifier: String,
}

/// `OAuth刷新请求参数`。
#[derive(Debug, Deserialize)]
pub struct OAuthRefreshRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 服务商。
    pub provider: String,
    /// OAuth 客户端标识。
    pub client_id: Option<String>,
}

impl AccountConfigRequestDto {
    pub(crate) fn to_overrides(&self) -> Result<MailServerOverrides, String> {
        Ok(MailServerOverrides {
            incoming_host: self.incoming_host.clone(),
            incoming_port: self.incoming_port,
            incoming_security: parse_security(self.incoming_security.as_deref())?,
            outgoing_host: self.outgoing_host.clone(),
            outgoing_port: self.outgoing_port,
            outgoing_security: parse_security(self.outgoing_security.as_deref())?,
        })
    }
}

impl AccountPrepareAddRequestDto {
    pub(crate) fn to_config_request(&self) -> AccountConfigRequestDto {
        AccountConfigRequestDto {
            email: self.email.clone(),
            incoming_host: self.incoming_host.clone(),
            incoming_port: self.incoming_port,
            incoming_security: self.incoming_security.clone(),
            outgoing_host: self.outgoing_host.clone(),
            outgoing_port: self.outgoing_port,
            outgoing_security: self.outgoing_security.clone(),
        }
    }
}

impl AccountProxySetRequestDto {
    pub(crate) fn into_config(self) -> Result<(AccountProxyConfig, Option<String>), String> {
        let config = AccountProxyConfig {
            account_id: Uuid::parse_str(&self.account_id).map_err(|error| error.to_string())?,
            kind: parse_proxy_kind(&self.proxy_kind)?,
            host: self.host.trim().to_owned(),
            port: self.port,
            username: self
                .username
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned),
        };
        Ok((config, self.password))
    }
}

impl IdentityUpsertRequestDto {
    pub(crate) fn into_identity(self) -> Result<Identity, String> {
        let account_id = Uuid::parse_str(&self.account_id).map_err(|error| error.to_string())?;
        let id = self
            .identity_id
            .as_deref()
            .map(Uuid::parse_str)
            .transpose()
            .map_err(|error| error.to_string())?
            .unwrap_or_else(Uuid::new_v4);
        let reply_to = self.reply_to_address.map(|address| EmailAddress {
            display_name: self.reply_to_display_name,
            address,
        });
        let signature_id = self
            .signature_id
            .as_deref()
            .map(Uuid::parse_str)
            .transpose()
            .map_err(|error| error.to_string())?;
        Ok(Identity {
            id,
            account_id,
            display_name: self.display_name,
            reply_to,
            signature_id,
            is_default: self.is_default,
        })
    }
}

impl SignatureUpsertRequestDto {
    pub(crate) fn into_signature(self) -> Result<Signature, String> {
        let account_id = Uuid::parse_str(&self.account_id).map_err(|error| error.to_string())?;
        let id = self
            .signature_id
            .as_deref()
            .map(Uuid::parse_str)
            .transpose()
            .map_err(|error| error.to_string())?
            .unwrap_or_else(Uuid::new_v4);
        Ok(Signature {
            id,
            account_id,
            name: self.name,
            text_body: self.text_body,
            html_body: self.html_body,
        })
    }
}

impl TemplateUpsertRequestDto {
    pub(crate) fn into_template(self) -> Result<MailTemplate, String> {
        let account_id = Uuid::parse_str(&self.account_id).map_err(|error| error.to_string())?;
        let id = self
            .template_id
            .as_deref()
            .map(Uuid::parse_str)
            .transpose()
            .map_err(|error| error.to_string())?
            .unwrap_or_else(Uuid::new_v4);
        Ok(MailTemplate {
            id,
            account_id,
            name: self.name,
            subject: self.subject,
            text_body: self.text_body,
            html_body: self.html_body,
        })
    }
}
