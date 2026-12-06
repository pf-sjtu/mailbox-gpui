use super::*;

// ── DTO ──────────────────────────────────────────────────────────

/// 退订项目数据。
#[derive(Debug, Serialize, Clone)]
pub struct UnsubscribeItemDto {
    /// 邮件标识。
    pub message_id: String,
    /// 账户标识。
    pub account_id: String,
    /// 账户邮件地址。
    pub account_email: String,
    /// 发件地址。
    pub from_address: String,
    /// 发件人显示名。
    pub from_display_name: Option<String>,
    /// 主题。
    pub subject: String,
    /// 日期时间（Unix 秒）。
    pub date_epoch: Option<i64>,
    /// 服务名称。
    pub service_name: String,
    /// 退订URL。
    pub unsubscribe_url: String,
    /// 域名。
    pub domain: String,
    /// 目标域名。
    pub target_domain: String,
    /// 域名数量最近 7 天。
    pub domain_count_7d: u32,
    /// 来源。
    pub source: String,
    /// `confidence`。
    pub confidence: f32,
}

/// 退订扫描结果。
#[derive(Debug, Serialize, Clone)]
pub struct UnsubscribeScanResultDto {
    /// 项目。
    pub items: Vec<UnsubscribeItemDto>,
    /// 已扫描。
    pub scanned: u32,
    /// 关键词命中。
    pub keyword_hits: u32,
    /// 排除项。
    pub excluded: u32,
    /// 缺少正文。
    pub missing_body: u32,
    /// 是否使用模型。
    pub used_llm: bool,
}

/// 退订扫描开始数据。
#[derive(Debug, Serialize)]
pub struct UnsubscribeScanStartDto {
    /// 任务标识。
    pub job_id: String,
}

/// 退订扫描状态请求参数。
#[derive(Debug, Deserialize)]
pub struct UnsubscribeScanStatusRequestDto {
    /// 任务标识。
    pub job_id: String,
}

/// 退订扫描状态。
#[derive(Debug, Serialize)]
pub struct UnsubscribeScanStatusDto {
    /// 任务标识。
    pub job_id: String,
    /// 状态。
    pub status: UnsubJobStatus,
    /// 阶段。
    pub phase: String,
    /// 邮件。
    pub message: String,
    /// 当前。
    pub current: u32,
    /// 总数。
    pub total: u32,
    /// 结果。
    pub result: Option<UnsubscribeScanResultDto>,
    /// 错误信息。
    pub error: Option<String>,
}

/// 退订排除关键词数据。
#[derive(Debug, Serialize)]
pub struct UnsubscribeExcludeKeywordsDto {
    /// 关键词。
    pub keywords: Vec<String>,
}

/// 退订排除关键词设置数据。
#[derive(Debug, Deserialize)]
pub struct UnsubscribeExcludeKeywordsSetDto {
    /// 关键词。
    pub keywords: Vec<String>,
}
