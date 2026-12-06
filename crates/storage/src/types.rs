use crate::*;

/// 从一次 IMAP 信封读取获得的新消息及对应远端坐标。
pub struct ImapEnvelopeIngest {
    /// 用于列表和搜索的本地信封。
    pub envelope: MessageEnvelope,
    /// 本次信封对应的远端文件夹、UID 和版本。
    pub mapping: ImapMessageUid,
    /// 服务端报告的完整 MIME 大小，服务端省略时为空；落库时拒绝超过 `i64::MAX` 的值。
    pub wire_size: Option<u64>,
}

/// 已与当前 IMAP UID 命名空间脱离的本地邮件快照。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImapLocalArchive {
    /// 本地邮件 ID。
    pub message_id: mailbox_core::MessageId,
    /// 邮件所属账户。
    pub account_id: mailbox_core::AccountId,
    /// 当前本地文件夹。
    pub folder_id: mailbox_core::FolderId,
    /// 用于核验远端副本的文件夹路径。
    pub folder_path: String,
    /// 文件夹当前已确认的 IMAP 代际。
    pub uid_validity: Option<u64>,
    /// 已保留的 RFC Message-ID。
    pub rfc_message_id: Option<String>,
    /// 保留的本地正文引用，引用并不证明文件仍可读。
    pub body_ref: Option<String>,
    /// 正文引用是否仅包含轻正文。
    pub body_partial: bool,
}

/// 一次本地同步提交后待投递的通知。持久化 intent 与 native dispatcher 解耦，崩溃后仍可恢复。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationIntent {
    /// 产生候选的同步提交身份；与 message ID 共同幂等。
    pub commit_id: String,
    /// 原始通知内容。
    pub notification: NewMailNotification,
    /// pending / suppressed / delivered。
    pub status: NotificationIntentStatus,
    /// native dispatcher 的失败次数。
    pub retry_count: u32,
    /// 下次允许重试的 epoch 秒；被 suppress/deliver 时为空。
    pub next_attempt_at_epoch_secs: Option<i64>,
    /// DND 或用户策略产生的不可重试抑制原因。
    pub suppressed_reason: Option<String>,
}

/// 从同一个只读快照计算的通知投递动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationDispatchAction {
    /// 终结为 suppressed 并记录稳定原因。
    Suppress(&'static str),
    /// 只更新应用内计数。
    CountOnly,
    /// 向系统提交单封邮件的通知。
    Banner {
        /// 此账户或文件夹允许播放声音。
        sound: bool,
    },
}

/// 远端核对对一条历史 outbox 操作的确定性结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutboxReconciliationResult {
    /// 已能证明目标远端状态已经满足，本地操作可完成。
    KnownDone,
    /// 已在目标夹核对到 Exchange 移动后的新身份。
    KnownEwsMove {
        /// 本地邮件。
        message_id: uuid::Uuid,
        /// 开始核对时的远端身份。
        previous_item_id: Option<String>,
        /// 已核对的远端身份。
        item_id: String,
    },
    /// 已能证明远端尚未执行，允许重新进入正常回放周期。
    ConfirmedNotApplied,
    /// 不能安全判定；保留核对状态并写稳定原因与冷却时间。
    Unknown {
        /// 稳定、可审计的未判定原因代码。
        reason_code: String,
    },
}

/// 持久通知 intent 的投递状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationIntentStatus {
    /// 等待 native dispatcher。
    Pending,
    /// 被 DND/用户策略明确抑制，不自动恢复。
    Suppressed,
    /// OS 已接收投递。
    Delivered,
}

/// 待写入全文索引的邮件内容。
pub struct SearchDocument<'a> {
    /// 邮件 id。
    pub message_id: mailbox_core::MessageId,
    /// 发件人显示名与地址。
    pub sender: &'a str,
    /// 收件人显示名与地址。
    pub recipients: &'a str,
    /// 主题。
    pub subject: &'a str,
    /// 正文文本。
    pub body: &'a str,
    /// 附件名聚合文本。
    pub attachment_name: &'a str,
}

/// 邮件附件的本地元数据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentMetadata {
    /// 附件文件名。
    pub filename: String,
    /// 附件 MIME 类型。
    pub mime_type: String,
    /// 附件 blob 引用。
    pub blob_ref: String,
}

/// Junk/Trash 过期清理候选：在删本地行之前入队服务端删除。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgedSpecialUseMessage {
    /// 本地邮件 ID。
    pub message_id: mailbox_core::MessageId,
    /// 所在文件夹。
    pub folder_id: mailbox_core::FolderId,
    /// IMAP mailbox 路径或 EWS `ews:` 路径。
    pub folder_path: String,
    /// 正文引用；Exchange 尚未下载时可保留 `ews-item:` 待读占位。
    pub body_ref: Option<String>,
}

/// 全文检索命中的索引字段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchHitField {
    /// 主题命中。
    Subject,
    /// 正文命中。
    Body,
    /// 发件人命中。
    Sender,
    /// 收件人命中。
    Recipients,
    /// 附件名命中。
    AttachmentName,
}

/// 搜索结果中可安全渲染的高亮文本片段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHighlightSpan {
    /// 原始文本片段。
    pub text: String,
    /// 是否为命中片段。
    pub highlighted: bool,
}

/// 单条全文搜索结果。
#[derive(Debug, Clone, PartialEq)]
pub struct SearchMessageResult {
    /// 本地邮件信封。
    pub envelope: MessageEnvelope,
    /// FTS5 rank，数值越小相关性越高。
    pub rank: f64,
    /// 第一页 LIKE 兜底仅返回少量提示结果，只有 SQL 主查询可以继续翻页。
    pub cursor: Option<SearchPageCursor>,
    /// 命中的索引字段。
    pub hit_fields: Vec<SearchHitField>,
    /// 主题高亮。
    pub subject_highlight: Vec<SearchHighlightSpan>,
    /// 列表摘要高亮。
    pub snippet_highlight: Vec<SearchHighlightSpan>,
}

/// 高级搜索的稳定排序键，由相关度、有效邮件日期和唯一行号组成。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchPageCursor {
    /// 继续首次查询选中的旧索引兜底。
    pub fallback: bool,
    /// 精确保存 FTS5 相关度的二进制表示。
    pub rank_bits: u64,
    /// 发件人或主题排序的规范化键。
    pub text_key: Option<String>,
    /// 邮件日期，无日期时使用入库时间。
    pub epoch: i64,
    /// 同分同秒时唯一的排序键。
    pub rowid: i64,
}

/// 搜索结果排序。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchSort {
    /// FTS5 相关度优先，非全文查询时回退为时间倒序。
    Relevance,
    /// 有效邮件时间倒序（缺失时回退入库时间）。
    #[default]
    CreatedDesc,
    /// 有效邮件时间正序（缺失时回退入库时间）。
    CreatedAsc,
    /// 发件人名称或地址 A–Z。
    Sender,
    /// 主题 A–Z。
    Subject,
}

impl SearchSort {
    /// 稳定的服务接口名称。
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::CreatedDesc => "created_desc",
            Self::CreatedAsc => "created_asc",
            Self::Sender => "sender",
            Self::Subject => "subject",
            Self::Relevance => "relevance",
        }
    }

    pub(crate) fn text_sql(self, table: &str) -> Option<String> {
        match self {
            Self::Sender => Some(format!(
                "lower(COALESCE(NULLIF({table}.from_display_name, ''), {table}.from_address, ''))"
            )),
            Self::Subject => Some(format!("lower(COALESCE({table}.subject, ''))")),
            _ => None,
        }
    }
}

/// 统计：发件人聚合行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailStatsSenderRow {
    /// 发件地址。
    pub address: String,
    /// 显示名。
    pub display_name: Option<String>,
    /// 封数。
    pub count: u32,
    /// 代表性主题（最多若干条）。
    pub subjects: Vec<String>,
}

/// 统计：域名聚合行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailStatsDomainRow {
    /// 发件人域名（小写）。
    pub domain: String,
    /// 封数。
    pub count: u32,
}

/// 收件箱宏观概览。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailStatsOverview {
    /// 收件箱总邮件数。
    pub total_inbox: u64,
    /// 收件箱未读数。
    pub unread_inbox: u64,
    /// 近 7 天收信量。
    pub last_7d: u64,
    /// 近 30 天收信量。
    pub last_30d: u64,
    /// 近 30 天有收信的日历天数。
    pub active_days_30d: u32,
    /// Top 发件人。
    pub top_senders: Vec<MailStatsSenderRow>,
    /// Top 域名。
    pub top_domains: Vec<MailStatsDomainRow>,
}

/// 全局脱敏实体字典条目（`deid_entities` 表）。占位符形态为 `[[KIND_ordinal]]`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeidEntityRecord {
    /// `deid_entities` 主键；`message_deid.spans` 中的 `entity_id` 引用此值。
    pub id: i64,
    /// 实体类别（如 PERSON / EMAIL / URL / PHONE）。
    pub kind: String,
    /// 归一化键；`(kind, normalized)` 唯一。
    pub normalized: String,
    /// 首次见到的原文形态，用于还原；同键再次命中不覆盖。
    pub original: String,
    /// kind 内单调递增编号，即占位符 `[[KIND_ordinal]]` 中的 n。
    pub ordinal: u32,
}

/// 邮件级脱敏档案中的一条 span（`message_deid.spans` BLOB 解码结果）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeidSpan {
    /// 起始偏移（Unicode 标量坐标，含）。
    pub start: u32,
    /// 结束偏移（不含）。
    pub end: u32,
    /// 指向 `deid_entities.id`。
    pub entity_id: u32,
    /// EMAIL/URL 的结构切分点（`local_end` / `host_end`）；其他 kind 为 0。
    pub split: u32,
}

/// 单封邮件 AI 总结与重要度记录（`message_ai_summaries` 表）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageAiSummaryRecord {
    /// 邮件 ID。
    pub message_id: mailbox_core::MessageId,
    /// `done` / `failed`。
    pub status: String,
    /// 已渲染的 Markdown 列表文本。
    pub summary: String,
    /// LLM 给出的原始重要度 0..=5；failed 时为空。
    pub importance: Option<u8>,
    /// 用户「保留」累计加分。
    pub importance_adjust: i32,
    /// 清理流程中用户是否已作出保留决定。
    pub reviewed: bool,
    /// 生成所用模型名。
    pub model: Option<String>,
    /// 评分来源：`jev_envelope` / `jev_body` / `llm`；历史行为 `None`（等同 `llm`）。
    pub grade_source: Option<String>,
    /// 输入是否被截断。
    pub truncated: bool,
    /// 累计尝试次数。
    pub attempts: u32,
    /// 最近一次失败原因。
    pub last_error: Option<String>,
    /// 最近更新时间（Unix 秒）。
    pub updated_at_epoch: i64,
}

impl MessageAiSummaryRecord {
    /// 有效重要度：`clamp(importance + importance_adjust, 0, 5)`；无原始评分时为 `None`。
    #[must_use]
    pub fn effective_importance(&self) -> Option<u8> {
        self.importance.map(|value| {
            let adjusted = i64::from(value).saturating_add(i64::from(self.importance_adjust));
            u8::try_from(adjusted.clamp(0, 5)).unwrap_or(0)
        })
    }

    /// 是否由 Jev（先验通道）写入：这类记录可被 LLM 覆盖，也不参与清理候选。
    #[must_use]
    pub fn is_jev_sourced(&self) -> bool {
        self.grade_source
            .as_deref()
            .is_some_and(|source| source.starts_with("jev_"))
    }
}

/// Jev 先验评分的两个阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JevGradeStage {
    /// 信封级：仅有主题/发件人/时间等元数据。
    Envelope,
    /// 正文级：正文已就位，用正文二次评分覆盖信封级结果。
    Body,
}

impl JevGradeStage {
    /// 写入 `message_ai_summaries.grade_source` 的稳定取值。
    #[must_use]
    pub const fn grade_source(self) -> &'static str {
        match self {
            Self::Envelope => "jev_envelope",
            Self::Body => "jev_body",
        }
    }

    /// 该阶段送入模型的是否为正文。
    #[must_use]
    pub const fn uses_body(self) -> bool {
        matches!(self, Self::Body)
    }
}

/// `message_ai_summaries.last_error` 的正文拉取失败前缀。
///
/// 正文下载失败与 LLM 总结失败共用 `failed` 状态，以该前缀区分：
/// 无正文时走正文重试预算，正文就位后 `BODY:` 记录按新候选进入总结阶段。
pub const BODY_FAILURE_PREFIX: &str = "BODY:";

/// 清理工作区候选（`list_ai_cleanup_candidates` 单查询结果）。
#[derive(Debug, Clone, PartialEq)]
pub struct AiCleanupCandidate {
    /// 邮件信封。
    pub envelope: MessageEnvelope,
    /// 有效重要度（`clamp(raw + adjust, 0, 5)`）。
    pub importance: u8,
    /// 已渲染的总结文本。
    pub summary: String,
}

/// 邮件级脱敏档案（按 `(message_id, input_hash)` 命中；不保存正文或脱敏后文本）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageDeidRecord {
    /// 服务侧策略版本（规则 + 模型 + 合并策略的组合串）。
    pub policy_version: String,
    /// 模型版本。
    pub model_version: String,
    /// span 列表；升序且互不重叠由写入方保证。
    pub spans: Vec<DeidSpan>,
}

/// `SQLite` WAL checkpoint 的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalCheckpoint {
    /// `SQLite` 报告锁争用。PASSIVE 还可能在 busy 为 false 时只回写一部分帧。
    pub busy: bool,
    /// WAL 中的帧数（非 WAL 模式为 -1）。
    pub log_frames: i64,
    /// 已回写到主库的帧数。
    pub checkpointed_frames: i64,
}

impl WalCheckpoint {
    /// 本次已回写全部 WAL 帧。
    #[must_use]
    pub fn completed(self) -> bool {
        !self.busy && self.log_frames >= 0 && self.checkpointed_frames == self.log_frames
    }
}

/// 与本地列表 SQL 的置顶、有效日期和全局行号降序一致。
pub type MailListCursor = (bool, i64, i64);

/// 稳定列表边界，编码时绑定当前排序。
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct SortedMailCursor {
    /// 排序方式。
    pub sort: SearchSort,
    /// 是否位于置顶区。
    pub pinned: bool,
    /// 发件人或主题的文本键。
    pub text: String,
    /// 实际参与排序的有效时间。
    pub epoch: i64,
    /// 数据库行号，用于严格区分并列邮件。
    pub rowid: i64,
}
