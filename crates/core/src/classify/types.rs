//! 多级邮件分类核心类型定义与跨层级合并逻辑。

use std::fmt;

use serde::{Deserialize, Serialize};

/// 收件箱顶级分类桶（L0/L1/L2 统一输出口径）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CategoryBucket {
    /// 优先重要邮件（VIP、同线程往返回复、安全告警、重要联系人直邮）。
    Priority,
    /// 需要用户待办确认或审批/会议邀请邮件。
    Action,
    /// 事务性通知（验证码、账单、物流、订单收据）。
    Transactional,
    /// 订阅、周报、营销推广邮件。
    Newsletter,
    /// 首次来信或待筛选发件人。
    Screener,
}

impl CategoryBucket {
    /// 返回与数据库 `category_bucket` 列一致的文本标识。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Priority => "priority",
            Self::Action => "action",
            Self::Transactional => "transactional",
            Self::Newsletter => "newsletter",
            Self::Screener => "screener",
        }
    }

    /// 从文本标识解析分类桶（大小写不敏感）。
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "priority" => Some(Self::Priority),
            "action" => Some(Self::Action),
            "transactional" => Some(Self::Transactional),
            "newsletter" => Some(Self::Newsletter),
            "screener" => Some(Self::Screener),
            _ => None,
        }
    }
}

impl fmt::Display for CategoryBucket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 事务/重要邮件细分标签。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubKind {
    /// 一次性登录或校验验证码。
    Otp,
    /// 账单、发票或扣款凭证。
    Bill,
    /// 快递物流与派送通知。
    Shipping,
    /// 账户安全告警与异常登录提醒。
    Security,
    /// 日历与会议邀请。
    Calendar,
}

impl SubKind {
    /// 返回与数据库 `sub_kind` 列一致的文本标识。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Otp => "otp",
            Self::Bill => "bill",
            Self::Shipping => "shipping",
            Self::Security => "security",
            Self::Calendar => "calendar",
        }
    }

    /// 从文本标识解析子类型（大小写不敏感）。
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "otp" => Some(Self::Otp),
            "bill" => Some(Self::Bill),
            "shipping" => Some(Self::Shipping),
            "security" => Some(Self::Security),
            "calendar" => Some(Self::Calendar),
            _ => None,
        }
    }
}

impl fmt::Display for SubKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 分类结果产生层级。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CategorySource {
    /// 毫秒级确定性规则引擎。
    L0,
    /// Jev 轻量先验评估。
    L1Jev,
    /// LLM 深度分诊。
    L2Llm,
    /// 用户手动归类覆盖。
    User,
}

impl CategorySource {
    /// 返回与数据库 `category_source` 列一致的文本标识。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::L0 => "l0",
            Self::L1Jev => "l1_jev",
            Self::L2Llm => "l2_llm",
            Self::User => "user",
        }
    }

    /// 从文本标识解析分类来源。
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "l0" => Some(Self::L0),
            "l1_jev" | "jev" | "jev_envelope" | "jev_body" => Some(Self::L1Jev),
            "l2_llm" | "llm" => Some(Self::L2Llm),
            "user" => Some(Self::User),
            _ => None,
        }
    }
}

impl fmt::Display for CategorySource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 从存储层批量读取供 L0 引擎运行的待分类邮件记录。
#[derive(Debug, Clone)]
#[allow(clippy::struct_excessive_bools, reason = "多维独立布尔分类信号")]
pub struct L0ClassifyRecord {
    /// 邮件 ID。
    pub message_id: crate::MessageId,
    /// 发件人地址。
    pub from_address: String,
    /// 发件人显示名。
    pub from_display_name: Option<String>,
    /// 邮件主题。
    pub subject: String,
    /// 邮件摘要片段。
    pub snippet: String,
    /// `In-Reply-To` 头值。
    pub in_reply_to: Option<String>,
    /// `References` 头值。
    pub references_ids: Option<String>,
    /// 同线程是否存在用户回复记录。
    pub has_user_replied_in_thread: bool,
    /// 发件人是否命中本地 VIP 联系人。
    pub is_vip: bool,
    /// 发件人是否命中联系人或历史收件人。
    pub is_known_contact: bool,
    /// 是否带有附件。
    pub has_attachment: bool,
    /// 正文 blob 引用（若已拉取可用于深度提取/日历探测）。
    pub body_ref: Option<String>,
}

/// L0 确定性分类输入上下文。
#[derive(Debug, Clone, Default)]
#[allow(clippy::struct_excessive_bools, reason = "多维独立布尔分类信号")]
pub struct ClassifyInput<'a> {
    /// 发件人邮箱地址。
    pub from_address: &'a str,
    /// 发件人显示名。
    pub from_display_name: Option<&'a str>,
    /// 邮件主题。
    pub subject: &'a str,
    /// 列表摘要片段。
    pub snippet: &'a str,
    /// 可选正文文本预览。
    pub body_preview: Option<&'a str>,
    /// 已解析请求头（键值对，如 `List-Unsubscribe`）。
    pub headers: &'a [(String, String)],
    /// `In-Reply-To` 头值。
    pub in_reply_to: Option<&'a str>,
    /// `References` 头值。
    pub references_ids: Option<&'a str>,
    /// 同线程是否存在用户回复记录。
    pub has_user_replied_in_thread: bool,
    /// 发件人是否命中本地 VIP 联系人。
    pub is_vip: bool,
    /// 发件人是否属于已知联系人或历史往来对象。
    pub is_known_contact: bool,
    /// 是否包含日历邀请（如 `text/calendar` / `.ics`）。
    pub has_calendar_invite: bool,
    /// 是否包含附件。
    pub has_attachments: bool,
}

/// L0 确定性分类结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassificationResult {
    /// 主分类桶。
    pub category_bucket: CategoryBucket,
    /// 细分标签。
    pub sub_kind: Option<SubKind>,
    /// 提取的一次性验证码。
    pub extracted_code: Option<String>,
    /// 分类来源。
    pub source: CategorySource,
    /// 是否命中硬优先级（OTP/安全/VIP/同线程回复），用于防止低层建议误降级。
    pub hard_priority: bool,
    /// 命中规则简短原因标识。
    pub reason: String,
}

/// 已有存储态分类状态，用于合并 L0/L1/L2 建议。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StoredClassificationState {
    /// 当前分类桶文本。
    pub category_bucket: Option<String>,
    /// 当前子类型文本。
    pub sub_kind: Option<String>,
    /// 当前来源文本。
    pub category_source: Option<String>,
    /// 用户手动覆盖值；非空时锁定分类不被自动引擎改写。
    pub category_override: Option<String>,
    /// 已提取的验证码。
    pub extracted_code: Option<String>,
}

/// 合并后的落库分类状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedClassification {
    /// 最终分类桶文本。
    pub category_bucket: String,
    /// 最终子类型文本。
    pub sub_kind: Option<String>,
    /// 最终分类来源文本。
    pub category_source: String,
    /// 用户手动覆盖值（如存在）。
    pub category_override: Option<String>,
    /// 最终保留的验证码。
    pub extracted_code: Option<String>,
    /// 是否允许修改 `messages.category_bucket`。
    pub bucket_updated: bool,
}

/// 合并已有分类状态与新产生的 L0/L1/L2/User 分类结果，严格尊重 `category_override`。
#[must_use]
pub fn merge_classification(
    existing: &StoredClassificationState,
    incoming_bucket: CategoryBucket,
    incoming_sub_kind: Option<SubKind>,
    incoming_code: Option<&str>,
    incoming_source: CategorySource,
    incoming_hard_priority: bool,
) -> MergedClassification {
    let preserved_code = incoming_code
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| existing.extracted_code.clone());
    let existing_sub = existing.sub_kind.as_deref().and_then(SubKind::parse);
    let existing_bucket = existing
        .category_bucket
        .as_deref()
        .and_then(CategoryBucket::parse);
    let existing_source = existing
        .category_source
        .as_deref()
        .and_then(CategorySource::parse);

    // 1. 用户手动锁定最高优先级：仅 User 可改写，其余层级只补充验证码/子类型元数据。
    if let Some(override_bucket) = existing
        .category_override
        .as_deref()
        .and_then(CategoryBucket::parse)
        && incoming_source != CategorySource::User
    {
        return keep_existing_bucket(
            override_bucket,
            incoming_sub_kind.or(existing_sub),
            CategorySource::User,
            Some(override_bucket.as_str().to_owned()),
            preserved_code,
        );
    }

    if incoming_source == CategorySource::User {
        return MergedClassification {
            category_bucket: incoming_bucket.as_str().to_owned(),
            sub_kind: incoming_sub_kind
                .or(existing_sub)
                .map(|s| s.as_str().to_owned()),
            category_source: CategorySource::User.as_str().to_owned(),
            category_override: Some(incoming_bucket.as_str().to_owned()),
            extracted_code: preserved_code,
            bucket_updated: true,
        };
    }

    // 2. 保护硬信号不被 L1(Jev) 误降级到 newsletter / screener。
    let has_hard_existing = existing_sub
        .is_some_and(|s| matches!(s, SubKind::Otp | SubKind::Security))
        || existing.extracted_code.is_some()
        || (existing_bucket == Some(CategoryBucket::Priority)
            && existing_source == Some(CategorySource::L0)
            && matches!(
                incoming_bucket,
                CategoryBucket::Newsletter | CategoryBucket::Screener
            ));
    if incoming_source == CategorySource::L1Jev
        && (has_hard_existing || existing_source == Some(CategorySource::L2Llm))
    {
        return keep_existing_bucket(
            existing_bucket.unwrap_or(incoming_bucket),
            existing_sub.or(incoming_sub_kind),
            existing_source.unwrap_or(CategorySource::L0),
            None,
            preserved_code,
        );
    }

    // 3. 当 L0 自身重新运行且已有更高级别 L2 结果时，除非本轮 L0 命中硬优先级，否则保留 L2 桶。
    if incoming_source == CategorySource::L0
        && existing_source == Some(CategorySource::L2Llm)
        && !incoming_hard_priority
    {
        return keep_existing_bucket(
            existing_bucket.unwrap_or(incoming_bucket),
            incoming_sub_kind.or(existing_sub),
            CategorySource::L2Llm,
            None,
            preserved_code,
        );
    }

    // 4. L2(LLM) 不得将明确 OTP 降级为 newsletter/screener。
    let final_bucket = if incoming_source == CategorySource::L2Llm
        && existing_sub == Some(SubKind::Otp)
        && matches!(
            incoming_bucket,
            CategoryBucket::Newsletter | CategoryBucket::Screener
        ) {
        CategoryBucket::Transactional
    } else {
        incoming_bucket
    };

    MergedClassification {
        category_bucket: final_bucket.as_str().to_owned(),
        sub_kind: incoming_sub_kind
            .or(existing_sub)
            .map(|s| s.as_str().to_owned()),
        category_source: incoming_source.as_str().to_owned(),
        category_override: None,
        extracted_code: preserved_code,
        bucket_updated: true,
    }
}

fn keep_existing_bucket(
    bucket: CategoryBucket,
    sub_kind: Option<SubKind>,
    source: CategorySource,
    category_override: Option<String>,
    extracted_code: Option<String>,
) -> MergedClassification {
    MergedClassification {
        category_bucket: bucket.as_str().to_owned(),
        sub_kind: sub_kind.map(|s| s.as_str().to_owned()),
        category_source: source.as_str().to_owned(),
        category_override,
        extracted_code,
        bucket_updated: false,
    }
}
