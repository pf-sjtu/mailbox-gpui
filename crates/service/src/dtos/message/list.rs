use super::*;

/// 邮件列表请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct MessageListRequestDto {
    /// 上限。
    pub limit: u32,
    /// 偏移量。
    pub offset: u32,
    /// 分类。
    #[serde(default)]
    #[allow(dead_code)]
    pub category: Option<String>,
}

/// 邮件列表文件夹请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct MessageListFolderRequestDto {
    /// 文件夹标识。
    pub folder_id: String,
    /// 上限。
    pub limit: u32,
    /// 偏移量。
    pub offset: u32,
    /// 模式。
    pub mode: String,
    /// 为 true 时聚合父夹及其全部后代文件夹的邮件（默认 false 保持兼容）。
    #[serde(default)]
    pub include_descendants: bool,
    /// 分类。
    #[serde(default)]
    #[allow(dead_code)]
    pub category: Option<String>,
}

/// 邮件列表会话请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct MessageListThreadRequestDto {
    /// 会话标识。
    pub thread_id: String,
    /// 上限。
    pub limit: u32,
    /// 偏移量。
    pub offset: u32,
}

/// 邮件信封数据。
#[derive(Debug, Serialize)]
#[allow(clippy::struct_excessive_bools)]
pub struct MessageEnvelopeDto {
    /// 邮件标识。
    pub message_id: String,
    /// 账户标识。
    pub account_id: String,
    /// 文件夹标识。
    pub folder_id: String,
    /// 会话标识。
    pub thread_id: Option<String>,
    /// 发件人显示名。
    pub from_display_name: Option<String>,
    /// 发件地址。
    pub from_address: String,
    /// 主题。
    pub subject: String,
    /// 片段。
    pub snippet: String,
    /// 是否已读。
    pub seen: bool,
    /// 是否已标星。
    pub flagged: bool,
    /// 是否已固定。
    pub pinned: bool,
    /// 是否包含附件。
    pub has_attachment: bool,
    /// 已缓存的首个用户附件名。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_attachment_name: Option<String>,
    /// 日期时间（Unix 秒）。
    pub date_epoch: Option<i64>,
    /// AI 有效重要度（0..=5）；无总结记录时为 None。
    pub importance: Option<u8>,
    /// 分类分组。
    pub category_bucket: Option<String>,
    /// `sub`类型。
    pub sub_kind: Option<String>,
    /// 提取结果代码。
    pub extracted_code: Option<String>,
    /// 稍后处理直到时间（Unix 秒）。
    pub snoozed_until_epoch: Option<i64>,
    /// 是否VIP。
    pub is_vip: bool,
}

/// 搜索查询请求参数。
#[derive(Debug, Deserialize)]
pub struct SearchQueryRequestDto {
    /// 查询。
    pub query: String,
    /// 上限。
    pub limit: u32,
    /// 偏移量。
    pub offset: u32,
    /// 账户标识。
    pub account_id: Option<String>,
    /// 文件夹标识。
    pub folder_id: Option<String>,
    /// 排序。
    pub sort: Option<String>,
    /// 创建之后。
    pub created_after: Option<String>,
    /// 创建之前。
    pub created_before: Option<String>,
    /// 游标模式。
    #[serde(default)]
    pub cursor_mode: bool,
    /// 之后。
    pub after: Option<String>,
    /// 原生列表叠加的筛选。
    #[serde(default)]
    pub filters: SearchFiltersDto,
}

/// 搜索文本外的列表过滤。
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct SearchFiltersDto {
    /// 未读、星标或附件。
    pub quick: SearchQuickFilter,
    /// 当前分类。
    pub category: Option<String>,
    /// 只搜索尚未到期的稍后提醒。
    pub snoozed: bool,
}

pub use mailbox_storage::SearchQuickFilter;

/// 搜索结果。
#[derive(Debug, Serialize)]
pub struct SearchResultDto {
    /// 游标模式首页的命中数。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_matches: Option<u64>,
    /// 邮件。
    pub message: MessageEnvelopeDto,
    /// 排序。
    pub rank: f64,
    /// 全文索引无结果时使用旧缓存匹配。
    pub legacy_fallback: bool,
    /// 续传。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub continuation: Option<String>,
    /// 命中字段。
    pub hit_fields: Vec<String>,
    /// 主题高亮。
    pub subject_highlight: Vec<SearchHighlightSpanDto>,
    /// 片段高亮。
    pub snippet_highlight: Vec<SearchHighlightSpanDto>,
}

/// 搜索高亮范围数据。
#[derive(Debug, Serialize)]
pub struct SearchHighlightSpanDto {
    /// 文本。
    pub text: String,
    /// 带高亮。
    pub highlighted: bool,
}

/// 邮件列表项目数据。
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MessageListItemDto {
    /// 邮件。
    Message(MessageEnvelopeDto),
    /// 会话。
    Thread(ThreadSummaryDto),
}

impl MessageEnvelopeDto {
    pub(crate) fn from_envelope(envelope: mailbox_core::MessageEnvelope) -> Self {
        // 读路径也修 mojibake，避免启动 heal 未覆盖/旧库时 UI 仍显示乱码。
        let subject = mailbox_backends::imap::fix_utf8_mojibake(&envelope.subject);
        let from_display_name = envelope
            .from
            .display_name
            .map(|name| mailbox_backends::imap::fix_utf8_mojibake(&name));
        let snippet = mailbox_backends::imap::fix_utf8_mojibake(&envelope.snippet);
        let snippet = if snippet
            .chars()
            .filter(|&ch| ch == '\u{fffd}')
            .nth(1)
            .is_some()
        {
            String::new()
        } else {
            match mailbox_core::preview::strip_image_placeholders(&snippet) {
                std::borrow::Cow::Borrowed(_) => snippet,
                std::borrow::Cow::Owned(cleaned) => cleaned.trim().to_owned(),
            }
        };
        let thread_id = envelope.thread_id.unwrap_or_else(|| {
            mailbox_core::compute_thread_id(envelope.account_id, &subject, &envelope.from.address)
        });
        Self {
            message_id: envelope.id.to_string(),
            account_id: envelope.account_id.to_string(),
            folder_id: envelope.folder_id.to_string(),
            thread_id: Some(thread_id.to_string()),
            from_display_name,
            from_address: envelope.from.address,
            subject,
            snippet,
            seen: envelope.seen,
            flagged: envelope.flagged,
            pinned: envelope.pinned,
            has_attachment: envelope.has_attachment,
            first_attachment_name: None,
            date_epoch: envelope.date_epoch,
            importance: None,
            category_bucket: envelope.category_bucket,
            sub_kind: envelope.sub_kind,
            extracted_code: envelope.extracted_code,
            snoozed_until_epoch: envelope.snoozed_until_epoch,
            is_vip: envelope.is_vip,
        }
    }
}

impl SearchResultDto {
    pub(crate) fn from_result(result: mailbox_storage::SearchMessageResult) -> Self {
        Self {
            total_matches: None,
            message: MessageEnvelopeDto::from_envelope(result.envelope),
            rank: result.rank,
            legacy_fallback: result.cursor.as_ref().is_some_and(|cursor| cursor.fallback),
            continuation: None,
            hit_fields: result
                .hit_fields
                .into_iter()
                .map(crate::message::search_hit_field_as_str)
                .map(str::to_owned)
                .collect(),
            subject_highlight: result
                .subject_highlight
                .into_iter()
                .map(SearchHighlightSpanDto::from_span)
                .collect(),
            snippet_highlight: result
                .snippet_highlight
                .into_iter()
                .map(SearchHighlightSpanDto::from_span)
                .collect(),
        }
    }
}

impl SearchHighlightSpanDto {
    pub(crate) fn from_span(span: SearchHighlightSpan) -> Self {
        Self {
            text: span.text,
            highlighted: span.highlighted,
        }
    }
}

/// 邮件列表分页请求参数。
#[derive(Debug, Deserialize)]
pub struct MessageListPageRequestDto {
    /// 列表排序，缺省为时间倒序。
    #[serde(default)]
    pub sort: Option<String>,
    /// 文件夹标识。
    pub folder_id: Option<String>,
    /// 账户标识列表。
    pub account_ids: Option<Vec<String>>,
    /// 上限。
    pub limit: u32,
    /// 分类。
    pub category: Option<String>,
    /// 之后。
    pub after: Option<String>,
    /// 截止。
    pub through: Option<String>,
}

/// 邮件列表分页数据。
#[derive(Debug, Serialize)]
pub struct MessageListPageDto {
    /// 项目。
    pub items: Vec<MessageEnvelopeDto>,
    /// 游标。
    pub cursors: Vec<String>,
    /// 最近游标。
    pub last_cursor: Option<String>,
    /// 是否还有下一页。
    pub has_more: bool,
}
