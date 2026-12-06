use super::*;

/// 临时邮箱服务配置（不含敏感的 admin 口令/JWT）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TempMailServiceConfig {
    /// Worker API 基址，如 `https://temp.example.com`。
    pub worker_base_url: String,
}

/// 新建临时地址的结果。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TempMailAddressCreated {
    /// 地址级 JWT（应写入 keyring，不落库）。
    pub jwt: String,
    /// 完整邮箱地址。
    pub address: String,
    /// 可选地址口令（服务端开启时）。
    #[serde(default)]
    pub password: Option<String>,
}

/// 服务端 AI 抽取项（对齐 `cloudflare_temp_email` 的 `metadata.ai_extract`）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TempMailAiExtract {
    /// 类型：`auth_code` / `auth_link` / `service_link` / `subscription_link` / `other_link`。
    pub kind: String,
    /// 抽取值（验证码或 URL）。
    pub value: String,
    /// 展示文案（链接常用）。
    #[serde(default)]
    pub label: Option<String>,
}

/// 一封临时邮箱邮件。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TempMailMessage {
    /// 服务端邮件 ID。
    pub id: i64,
    /// 发件人。
    pub source: String,
    /// 收件地址。
    pub address: String,
    /// 主题。
    pub subject: String,
    /// 原始 MIME。
    pub raw: String,
    /// 服务端创建时间字符串。
    pub created_at: String,
    /// 服务端 AI 抽取的验证码（可能为空）。
    #[serde(default)]
    pub server_codes: Vec<String>,
    /// 结构化 AI 抽取（验证码/链接等）。
    #[serde(default)]
    pub ai_extracts: Vec<TempMailAiExtract>,
}

/// 临时邮箱发送请求。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TempMailSendRequest {
    /// 可选发件显示名。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_name: Option<String>,
    /// 可选收件人显示名。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_name: Option<String>,
    /// 收件邮箱地址。
    pub to_mail: String,
    /// 邮件主题。
    pub subject: String,
    /// 正文是否为 HTML。
    pub is_html: bool,
    /// 邮件正文。
    pub content: String,
}

/// 临时邮箱发送结果。不同部署返回字段不完全一致，保留常用状态和原始提示。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TempMailSendResult {
    /// 稳定状态，通常为 `ok` 或远端返回的状态字符串。
    pub status: String,
    /// 远端是否保存到 sendbox；旧部署可能不返回。
    #[serde(default)]
    pub saved: Option<bool>,
    /// 远端提示或错误消息。
    #[serde(default)]
    pub message: Option<String>,
}

impl TempMailSendResult {
    /// HTTP 2xx 仍可能带业务失败字段；`ok`/`success` 才算发出。
    #[must_use]
    pub fn is_success(&self) -> bool {
        temp_mail_status_ok(&self.status)
    }
}

/// `address_sender` 发信额度行（admin 列表）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TempMailAddressSender {
    /// `address_sender.id`（更新余额时用，不是 address 表 id）。
    pub id: i64,
    /// 完整邮箱地址。
    pub address: String,
    /// 剩余可发送封数。
    pub balance: i64,
    /// 是否启用发信。
    pub enabled: bool,
}

/// 临时邮箱已发送记录。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TempMailSentMessage {
    /// 服务端已发送记录 ID。
    pub id: i64,
    /// 收件邮箱地址。
    pub to_mail: String,
    /// 可选收件人显示名。
    #[serde(default)]
    pub to_name: Option<String>,
    /// 邮件主题。
    pub subject: String,
    /// 服务端创建时间字符串。
    pub created_at: String,
    /// 可选发送状态。
    #[serde(default)]
    pub status: Option<String>,
    /// 正文（从 sendbox.raw JSON 解出；列表可选）。
    #[serde(default)]
    pub content: Option<String>,
    /// 正文是否 HTML。
    #[serde(default)]
    pub is_html: Option<bool>,
}

/// Admin 地址列表中的临时邮箱地址。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TempMailAdminAddress {
    /// 服务端地址 ID。
    pub id: i64,
    /// 完整邮箱地址。
    pub address: String,
    /// 创建时间字符串。
    #[serde(default)]
    pub created_at: Option<String>,
    /// 更新时间字符串。
    #[serde(default)]
    pub updated_at: Option<String>,
    /// 收件数。
    #[serde(default)]
    pub mail_count: i64,
    /// 发件数。
    #[serde(default)]
    pub send_count: i64,
    /// 地址来源信息。
    #[serde(default)]
    pub source_meta: Option<String>,
}

/// Admin 分页响应。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TempMailAdminPage<T> {
    /// 当前页结果。
    pub results: Vec<T>,
    /// 总数；上游仅 offset=0 时返回有效 count。
    pub count: i64,
}

/// Admin 用户列表中的临时邮箱地址（旧端点兼容，不作为地址列表主来源）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TempMailAdminUser {
    /// 服务端用户/地址 ID（不同部署可能没有）。
    #[serde(default)]
    pub id: Option<i64>,
    /// 完整邮箱地址。
    pub address: String,
    /// 服务端创建时间字符串（不同部署可能没有）。
    #[serde(default)]
    pub created_at: Option<String>,
}

/// 临时邮箱开放设置（部分字段）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct TempMailSettings {
    /// 可用域名。
    pub domains: Vec<String>,
    /// 服务端版本。
    #[serde(default)]
    pub version: Option<String>,
}

/// `cloudflare_temp_email` Worker HTTP 客户端。
#[derive(Debug, Clone)]
pub struct TempMailClient {
    pub(crate) config: TempMailServiceConfig,
    pub(crate) http: reqwest::Client,
}
