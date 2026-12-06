use super::*;

/// HTML 远程资源类型。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RemoteResourceKind {
    /// 图片资源。
    Image,
    /// 样式表。
    Stylesheet,
    /// 字体或 CSS 中引用的资源。
    CssUrl,
    /// iframe 嵌入。
    Iframe,
    /// 其他远程资源。
    Other,
}

/// 被 HTML 邮件引用的远程资源。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RemoteResourceCandidate {
    /// 资源类型。
    pub kind: RemoteResourceKind,
    /// 原始 URL。
    pub url: String,
    /// 当前策略是否默认拦截。
    pub blocked: bool,
    /// 是否疑似追踪像素。
    pub tracking_pixel: bool,
}

/// 可疑链接原因。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SuspiciousLinkReason {
    /// 显示文本是域名/URL，但与真实 href host 不一致。
    DisplayDomainMismatch,
    /// 目标 host 是 IP 地址。
    IpAddressHost,
    /// 目标 host 含 punycode，同形字风险。
    PunycodeHost,
    /// 使用已知短链域名。
    KnownShortener,
    /// URL 畸形或包含非法编码。
    MalformedUrl,
    /// URL 过长或疑似混淆。
    ObfuscatedUrl,
}

/// HTML 邮件安全扫描结果。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MailSecurityScanResult {
    /// 默认会被阻止加载的远程资源。
    pub remote_resources: Vec<RemoteResourceCandidate>,
    /// 疑似追踪像素数量。
    pub tracking_pixel_count: usize,
    /// 可疑链接列表。
    pub suspicious_links: Vec<SuspiciousLinkFinding>,
    /// 是否存在钓鱼风险信号。
    pub has_phishing_risk: bool,
}

/// 可疑链接发现。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SuspiciousLinkFinding {
    /// 链接展示文本。
    pub display_text: String,
    /// href 原文。
    pub href: String,
    /// 解析出的目标 host。
    pub target_host: Option<String>,
    /// 风险原因，可多项并存。
    pub reasons: Vec<SuspiciousLinkReason>,
}
