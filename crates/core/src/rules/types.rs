use super::*;

/// 自动转发标记头：每经一次本客户端转发追加一个，用于环路跳数控制。
pub const FORWARD_MARKER_HEADER: &str = "X-Mailbox-Forwarded";

/// 默认最大转发跳数，超过即判定为潜在环路。
pub const DEFAULT_MAX_FORWARD_HOPS: u32 = 3;

/// 规则条件组合方式。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RuleMatchKind {
    /// 全部条件满足（AND）。
    All,
    /// 任一条件满足（OR）。
    Any,
}

impl RuleMatchKind {
    /// 稳定小写字符串。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Any => "any",
        }
    }

    /// 从字符串解析。
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "all" => Some(Self::All),
            "any" => Some(Self::Any),
            _ => None,
        }
    }
}

/// 条件作用字段。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConditionField {
    /// 发件人地址。
    From,
    /// 收件人地址（任一 To 命中）。
    To,
    /// 抄送地址（任一 Cc 命中）。
    Cc,
    /// 主题。
    Subject,
    /// 任意指定头（大小写不敏感）。
    Header(String),
}

impl ConditionField {
    /// 持久化字符串：`header:<name>` 表示具体头。
    #[must_use]
    pub fn as_storage(&self) -> String {
        match self {
            Self::From => "from".to_owned(),
            Self::To => "to".to_owned(),
            Self::Cc => "cc".to_owned(),
            Self::Subject => "subject".to_owned(),
            Self::Header(name) => format!("header:{name}"),
        }
    }

    /// 从持久化字符串解析。
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        if let Some(name) = value.strip_prefix("header:") {
            return Some(Self::Header(name.to_owned()));
        }
        match value.to_ascii_lowercase().as_str() {
            "from" => Some(Self::From),
            "to" => Some(Self::To),
            "cc" => Some(Self::Cc),
            "subject" => Some(Self::Subject),
            _ => None,
        }
    }
}

/// 条件匹配运算。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConditionOp {
    /// 包含子串（大小写不敏感）。
    Contains,
    /// 不包含子串。
    NotContains,
    /// 完全相等（大小写不敏感）。
    Equals,
    /// 前缀匹配。
    StartsWith,
    /// 后缀匹配。
    EndsWith,
}

impl ConditionOp {
    /// 稳定小写字符串。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Contains => "contains",
            Self::NotContains => "not_contains",
            Self::Equals => "equals",
            Self::StartsWith => "starts_with",
            Self::EndsWith => "ends_with",
        }
    }

    /// 从字符串解析。
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "contains" => Some(Self::Contains),
            "not_contains" => Some(Self::NotContains),
            "equals" => Some(Self::Equals),
            "starts_with" => Some(Self::StartsWith),
            "ends_with" => Some(Self::EndsWith),
            _ => None,
        }
    }
}

/// 单条规则条件。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RuleCondition {
    /// 作用字段。
    pub field: ConditionField,
    /// 匹配运算。
    pub op: ConditionOp,
    /// 比较值。
    pub value: String,
}

/// 规则动作类型。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RuleActionKind {
    /// 移动到文件夹（参数为文件夹路径/ID）。
    MoveToFolder,
    /// 复制到文件夹。
    CopyToFolder,
    /// 添加标签。
    AddLabel,
    /// 标记已读。
    MarkRead,
    /// 标星。
    Flag,
    /// 标记为垃圾。
    MarkJunk,
    /// 删除。
    Delete,
    /// 转发到地址（参数为目标地址）。
    Forward,
    /// 设置收件箱分类桶（参数为分类标识）。
    SetCategory,
    /// 跳过通知横幅提醒。
    SkipNotification,
    /// 停止后续规则。
    Stop,
}

impl RuleActionKind {
    /// 稳定小写字符串。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MoveToFolder => "move_to_folder",
            Self::CopyToFolder => "copy_to_folder",
            Self::AddLabel => "add_label",
            Self::MarkRead => "mark_read",
            Self::Flag => "flag",
            Self::MarkJunk => "mark_junk",
            Self::Delete => "delete",
            Self::Forward => "forward",
            Self::SetCategory => "set_category",
            Self::SkipNotification => "skip_notification",
            Self::Stop => "stop",
        }
    }

    /// 从字符串解析。
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "move_to_folder" => Some(Self::MoveToFolder),
            "copy_to_folder" => Some(Self::CopyToFolder),
            "add_label" => Some(Self::AddLabel),
            "mark_read" => Some(Self::MarkRead),
            "flag" => Some(Self::Flag),
            "mark_junk" => Some(Self::MarkJunk),
            "delete" => Some(Self::Delete),
            "forward" => Some(Self::Forward),
            "set_category" => Some(Self::SetCategory),
            "skip_notification" => Some(Self::SkipNotification),
            "stop" => Some(Self::Stop),
            _ => None,
        }
    }
}

/// 单条规则动作。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RuleAction {
    /// 动作类型。
    pub kind: RuleActionKind,
    /// 动作参数（文件夹/标签/转发地址等），无参为空串。
    pub argument: String,
}

/// 一条过滤规则。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MailRule {
    /// 规则 ID。
    pub id: uuid::Uuid,
    /// 所属账户。
    pub account_id: AccountId,
    /// 展示名。
    pub name: String,
    /// 是否启用。
    pub enabled: bool,
    /// 执行顺序，越小越先（同序按 name）。
    pub priority: i64,
    /// 条件组合方式。
    pub match_kind: RuleMatchKind,
    /// 条件列表。
    pub conditions: Vec<RuleCondition>,
    /// 动作列表。
    pub actions: Vec<RuleAction>,
    /// 命中后是否停止执行后续规则。
    pub stop_after_match: bool,
}

/// 规则评估所需的邮件上下文。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MessageMatchContext {
    /// 发件人地址。
    pub from: String,
    /// 收件人地址列表。
    pub to: Vec<String>,
    /// 抄送地址列表。
    pub cc: Vec<String>,
    /// 主题。
    pub subject: String,
    /// 头部 `(name, value)` 列表（name 大小写不敏感）。
    pub headers: Vec<(String, String)>,
    /// 是否带附件。
    pub has_attachment: bool,
}

impl MessageMatchContext {
    pub(crate) fn field_values(&self, field: &ConditionField) -> Vec<&str> {
        match field {
            ConditionField::From => vec![self.from.as_str()],
            ConditionField::To => self.to.iter().map(String::as_str).collect(),
            ConditionField::Cc => self.cc.iter().map(String::as_str).collect(),
            ConditionField::Subject => vec![self.subject.as_str()],
            ConditionField::Header(name) => self
                .headers
                .iter()
                .filter(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.as_str())
                .collect(),
        }
    }
}

/// 自动转发目标地址的验证状态。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ForwardStatus {
    /// 待验证（已请求验证邮件，等待对方确认）。
    Pending,
    /// 已验证。
    Verified,
    /// 验证失败/被拒。
    Failed,
}

impl ForwardStatus {
    /// 稳定小写字符串。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Verified => "verified",
            Self::Failed => "failed",
        }
    }

    /// 从字符串解析。
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "pending" => Some(Self::Pending),
            "verified" => Some(Self::Verified),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

/// 自动转发目标地址及其验证状态。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ForwardTarget {
    /// 目标 ID。
    pub id: uuid::Uuid,
    /// 所属账户。
    pub account_id: AccountId,
    /// 目标地址（归一化）。
    pub address: String,
    /// 验证状态。
    pub status: ForwardStatus,
    /// 是否保留副本（`redirect :copy`）。
    pub keep_copy: bool,
}

/// 转发环路判定结果。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ForwardDecision {
    /// 允许转发。
    Allow,
    /// 已达最大跳数，阻止。
    BlockedHopLimit,
    /// 系统/自动邮件，跳过转发。
    SkippedSystemMail,
    /// 已转发到同一地址（去重），跳过。
    SkippedDuplicate,
}

/// vacation 自动回复判定。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VacationDecision {
    /// 应回复。
    Reply,
    /// 期限外。
    OutOfWindow,
    /// 系统/列表邮件跳过。
    SkippedSystemMail,
    /// 去重期内已回复过该发件人。
    AlreadyReplied,
}
