// tempmail 领域的 DTO 定义，从 dtos.rs 拆出。
// 通过 `use crate::*` 继承 main.rs 的顶层 use（与 dtos 父模块的 `use super::*` 等效路径）。
#![allow(clippy::struct_excessive_bools, clippy::too_many_arguments)]
#[allow(clippy::wildcard_imports)]
use crate::*;

/// 临时邮箱设置请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct TempMailSettingsRequestDto {
    /// 留空则用 `~/.config/mailbox/settings.json` 里持久化的 worker 域名。
    #[serde(default)]
    pub worker_base_url: Option<String>,
}

/// 临时邮箱设置数据。
#[derive(Debug, Serialize)]
pub struct TempMailSettingsDto {
    /// 域名。
    pub domains: Vec<String>,
    /// 版本。
    pub version: Option<String>,
}

/// 临时邮箱配置设置请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct TempMailConfigSetRequestDto {
    /// Worker API 域名或完整 URL（如 `cf-mail-api.example.com`）。
    pub worker_domain: String,
    /// 邮箱域名（如 `cf-mail.example.com`）。
    pub email_domain: String,
    /// 可选 admin 口令，提供则写入 keyring（不落 settings）。
    pub admin_password: Option<String>,
    /// 是否自动授予发信额度（Admin）。
    #[serde(default)]
    pub auto_grant_send: Option<bool>,
    /// 自动授予的最小余额。
    #[serde(default)]
    pub auto_grant_balance: Option<u32>,
}

/// 临时邮箱配置状态。
#[derive(Debug, Serialize)]
pub struct TempMailConfigStatusDto {
    /// 全局收件箱启用。
    pub global_inbox_enabled: bool,
    /// 后台任务域名。
    pub worker_domain: Option<String>,
    /// 邮件地址域名。
    pub email_domain: Option<String>,
    /// 是否包含管理密码。
    pub has_admin_password: bool,
    /// 发送前是否用 Admin 自动补 `address_sender` 额度。
    pub auto_grant_send: bool,
    /// 自动授予最小余额。
    pub auto_grant_balance: u32,
}

/// 临时邮箱创建请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct TempMailCreateRequestDto {
    /// 后台任务基础URL。
    #[serde(default)]
    pub worker_base_url: Option<String>,
    /// 名称。
    pub name: Option<String>,
    /// 域名。
    pub domain: Option<String>,
    /// 标签。
    pub label: Option<String>,
}

/// 临时邮箱地址数据。
#[derive(Debug, Serialize)]
pub struct TempMailAddressDto {
    /// 标识。
    pub id: String,
    /// 地址。
    pub address: String,
    /// 域名。
    pub domain: String,
    /// 远端标识。
    pub remote_id: Option<i64>,
    /// 标签。
    pub label: Option<String>,
    /// 创建Unix 秒。
    pub created_epoch_secs: i64,
    /// 是否包含在统一。
    pub include_in_unified: bool,
    /// 状态。
    pub status: String,
    /// 未读数量。
    pub unread_count: i64,
    /// 最近轮询时间。
    pub last_polled_at: Option<i64>,
    /// 邮件数量。
    pub mail_count: i64,
    /// 发送数量。
    pub send_count: i64,
    /// 最新邮件。
    pub latest_mail: Option<TempMailMessageDto>,
}

impl TempMailAddressDto {
    pub(crate) fn from_local(address: mailbox_core::TempMailLocalAddress) -> Self {
        Self {
            id: address.id.to_string(),
            address: address.address,
            domain: address.domain,
            remote_id: address.remote_id,
            label: address.label,
            created_epoch_secs: address.created_epoch_secs,
            include_in_unified: false,
            status: "active".to_owned(),
            unread_count: 0,
            last_polled_at: None,
            mail_count: 0,
            send_count: 0,
            latest_mail: None,
        }
    }
}

/// 临时邮箱拉取请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct TempMailFetchRequestDto {
    /// 临时邮箱地址标识。
    pub temp_address_id: String,
    /// 后台任务基础URL。
    #[serde(default)]
    pub worker_base_url: Option<String>,
    /// 上限。
    pub limit: Option<u32>,
    /// 偏移量。
    pub offset: Option<u32>,
}

/// 对齐 `cloudflare_temp_email` AI 抽取项。
#[derive(Debug, Clone, Serialize)]
pub struct TempMailAiExtractDto {
    /// `auth_code` / `auth_link` / `service_link` / `subscription_link` / `other_link`。
    pub kind: String,
    /// 值。
    pub value: String,
    /// 标签。
    pub label: Option<String>,
}

/// 临时邮箱邮件数据。
#[derive(Debug, Clone, Serialize)]
pub struct TempMailMessageDto {
    /// 标识。
    pub id: i64,
    /// 来源。
    pub source: String,
    /// 主题。
    pub subject: String,
    /// 创建。
    pub created_at: String,
    /// 识别出的验证码（服务端 AI 抽取优先，回退本地启发式）。
    pub codes: Vec<String>,
    /// 结构化 AI 抽取（验证码/链接），供仪表盘与列表展示。
    #[serde(default)]
    pub extracts: Vec<TempMailAiExtractDto>,
}

/// 临时邮箱邮件详情数据。
#[derive(Debug, Serialize)]
pub struct TempMailMessageDetailDto {
    /// 标识。
    pub id: i64,
    /// 来源。
    pub source: String,
    /// 主题。
    pub subject: String,
    /// 创建。
    pub created_at: String,
    /// 原始。
    pub raw: Option<String>,
    /// 文本。
    pub text: Option<String>,
    /// HTML。
    pub html: Option<String>,
    /// 代码列表。
    pub codes: Vec<String>,
    /// `extracts`。
    #[serde(default)]
    pub extracts: Vec<TempMailAiExtractDto>,
}

/// 临时邮箱邮件详情请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct TempMailMessageDetailRequestDto {
    /// 临时邮箱地址标识。
    pub temp_address_id: String,
    /// 邮件标识。
    pub mail_id: i64,
    /// 后台任务基础URL。
    #[serde(default)]
    pub worker_base_url: Option<String>,
}

/// 临时邮箱发送请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct TempMailSendRequestDto {
    /// 发送意图标识。
    #[serde(default)]
    pub send_intent_id: Option<String>,
    /// 是否确认之前的未已发送。
    #[serde(default)]
    pub confirm_previous_not_sent: bool,
    /// 是否检查意图仅。
    #[serde(default)]
    pub check_intent_only: bool,
    /// 临时邮箱地址标识。
    pub temp_address_id: String,
    /// 后台任务基础URL。
    #[serde(default)]
    pub worker_base_url: Option<String>,
    /// 发件人名称。
    pub from_name: Option<String>,
    /// 收件人名称。
    pub to_name: Option<String>,
    /// 收件人邮件。
    pub to_mail: String,
    /// 主题。
    pub subject: String,
    /// 是否HTML。
    pub is_html: bool,
    /// 内容。
    pub content: String,
}

/// 临时邮箱发送结果。
#[derive(Debug, Serialize)]
pub struct TempMailSendResultDto {
    /// 状态。
    pub status: String,
    /// 已保存。
    pub saved: Option<bool>,
    /// 邮件。
    pub message: Option<String>,
}

/// 临时邮箱发件箱请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct TempMailSendboxRequestDto {
    /// 临时邮箱地址标识。
    pub temp_address_id: String,
    /// 后台任务基础URL。
    #[serde(default)]
    pub worker_base_url: Option<String>,
    /// 上限。
    pub limit: Option<u32>,
    /// 偏移量。
    pub offset: Option<u32>,
}

/// 临时邮箱已发送数据。
#[derive(Debug, Serialize)]
pub struct TempMailSentDto {
    /// 标识。
    pub id: i64,
    /// 收件人邮件。
    pub to_mail: String,
    /// 收件人名称。
    pub to_name: Option<String>,
    /// 主题。
    pub subject: String,
    /// 创建。
    pub created_at: String,
    /// 状态。
    pub status: Option<String>,
    /// 正文（sendbox.raw 解出）；可能为空。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// 是否HTML。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_html: Option<bool>,
}

/// 临时邮箱固定请求参数。
#[derive(Debug, Clone, Deserialize)]
#[allow(clippy::struct_field_names)]
pub struct TempMailPinRequestDto {
    /// 临时邮箱地址标识。
    pub temp_address_id: String,
    /// 邮件标识。
    pub mail_id: i64,
    /// 目标账户标识。
    pub target_account_id: String,
    /// 目标文件夹标识。
    pub target_folder_id: Option<String>,
}

/// 临时邮箱固定结果。
#[derive(Debug, Serialize)]
pub struct TempMailPinResultDto {
    /// 邮件标识。
    pub message_id: String,
    /// 临时邮箱标识。
    pub temp_mail_id: i64,
    /// 是否已固定。
    pub pinned: bool,
}

/// 临时邮箱固定地址请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct TempMailPinAddressRequestDto {
    /// 临时邮箱地址标识。
    pub temp_address_id: String,
}

/// 临时邮箱固定地址结果。
#[derive(Debug, Serialize)]
pub struct TempMailPinAddressResultDto {
    /// 账户标识。
    pub account_id: String,
    /// 地址。
    pub address: String,
    /// 是否已固定。
    pub pinned: bool,
    /// Pin 后本地 Inbox 文件夹 id，便于前端跳转。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inbox_folder_id: Option<String>,
    /// 本次同步落入本地的邮件数。
    #[serde(default)]
    pub synced_count: i64,
}

/// 临时邮箱删除请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct TempMailDeleteRequestDto {
    /// 标识。
    pub id: String,
}

/// 云端地址搜索（Admin `/admin/address?query=`）。
#[derive(Debug, Clone, Deserialize)]
pub struct TempMailAddressSearchRequestDto {
    /// 关键字（本地部分/完整地址/域名片段）；空串表示按更新时间浏览云端分页。
    #[serde(default)]
    pub query: Option<String>,
    /// 上限。
    #[serde(default)]
    pub limit: Option<u32>,
    /// 偏移量。
    #[serde(default)]
    pub offset: Option<u32>,
}

/// 临时邮箱地址搜索结果。
#[derive(Debug, Serialize)]
pub struct TempMailAddressSearchResultDto {
    /// 项目。
    pub items: Vec<TempMailAddressDto>,
    /// 云端匹配总数（Admin `count`）。
    pub total: i64,
    /// 上限。
    pub limit: u32,
    /// 偏移量。
    pub offset: u32,
    /// 查询。
    pub query: String,
}

/// 将云端地址引入本地（写 `remote_id` + JWT），便于打开收件与 pin。
#[derive(Debug, Clone, Deserialize)]
pub struct TempMailAdoptAddressRequestDto {
    /// Admin 侧地址数字 ID。
    pub remote_id: i64,
    /// 完整邮箱；若省略则尝试按 `remote_id` 再查一页（不可靠），建议前端必传。
    #[serde(default)]
    pub address: Option<String>,
    /// 标签。
    #[serde(default)]
    pub label: Option<String>,
}
