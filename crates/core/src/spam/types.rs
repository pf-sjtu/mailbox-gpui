use super::*;

/// 发件人过滤条目类型。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SenderFilterKind {
    /// 黑名单：命中即判为垃圾。
    Block,
    /// 白名单：命中即豁免。
    Allow,
}

impl SenderFilterKind {
    /// 稳定小写字符串。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Allow => "allow",
        }
    }

    /// 从字符串解析。
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "block" => Some(Self::Block),
            "allow" => Some(Self::Allow),
            _ => None,
        }
    }
}

/// 过滤匹配范围。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SenderFilterScope {
    /// 精确地址匹配。
    Address,
    /// 域名级匹配（含子域）。
    Domain,
}

impl SenderFilterScope {
    /// 稳定小写字符串。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Address => "address",
            Self::Domain => "domain",
        }
    }

    /// 从字符串解析。
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "address" => Some(Self::Address),
            "domain" => Some(Self::Domain),
            _ => None,
        }
    }
}

/// 单条发件人过滤规则。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SenderFilter {
    /// 规则 ID。
    pub id: uuid::Uuid,
    /// 限定账户；`None` 为全局规则。
    pub account_id: Option<AccountId>,
    /// 规则类型。
    pub kind: SenderFilterKind,
    /// 匹配范围。
    pub scope: SenderFilterScope,
    /// 归一化后的匹配值（地址或域名，小写、地址去 `+tag`）。
    pub pattern: String,
}

/// 发件人名单判定结果。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SenderListDecision {
    /// 命中黑名单。
    Blocked,
    /// 命中白名单。
    Allowed,
    /// 无命中。
    NoMatch,
}

/// 服务端反垃圾信号汇总（来自 `X-Spam-*` / rspamd / `Authentication-Results`）。
///
/// 仅用于展示，不做本地硬拦截。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SpamSignals {
    /// `X-Spam-Flag: YES` 或 `X-Spam-Status: Yes`。
    pub flagged: bool,
    /// 解析到的垃圾分数（`X-Spam-Score` 或 rspamd score）。
    pub score: Option<f64>,
    /// SPF 结果（pass/fail/softfail/neutral/none）。
    pub spf: Option<String>,
    /// DKIM 结果。
    pub dkim: Option<String>,
    /// DMARC 结果。
    pub dmarc: Option<String>,
}

/// 朴素贝叶斯分类器的 token 计数。可由 storage 持久化后重建。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct BayesTokenCounts {
    /// 每个 token 在垃圾邮件中出现的训练计数。
    pub spam: HashMap<String, u32>,
    /// 每个 token 在正常邮件中出现的训练计数。
    pub ham: HashMap<String, u32>,
    /// 已训练的垃圾邮件数。
    pub spam_messages: u32,
    /// 已训练的正常邮件数。
    pub ham_messages: u32,
}

/// token 训练方向。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BayesLabel {
    /// 垃圾邮件。
    Spam,
    /// 正常邮件。
    Ham,
}
