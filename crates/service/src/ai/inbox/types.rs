use super::*;

pub(crate) const INBOX_SUMMARY_CACHE_FILE: &str = "ai_inbox_summary.json";
pub(crate) const INBOX_SUMMARY_SOFT_CAP: u32 = 200;
pub(crate) const PER_MESSAGE_BODY_CHARS: usize = 1_600;
pub(crate) const BATCH_CONCURRENCY: usize = 3;
pub(crate) const INBOX_SUMMARY_FEATURE: &str = "inbox_summary";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct InboxSummaryScope {
    pub(crate) account_ids: Vec<Uuid>,
    pub(crate) configuration_sha256: String,
    pub(crate) read_since_epoch: i64,
    pub(crate) utc_offset_secs: i64,
    pub(crate) data_snapshot_epoch: i64,
    pub(crate) deid_policy_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct InboxSummaryMessageRef {
    pub(crate) r#ref: String,
    pub(crate) message_id: String,
    pub(crate) account_id: String,
    pub(crate) folder_id: String,
    pub(crate) subject: String,
    pub(crate) from_address: String,
    pub(crate) date_epoch: Option<i64>,
    pub(crate) seen: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct InboxSummaryItem {
    pub(crate) title: String,
    pub(crate) detail: String,
    pub(crate) refs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct InboxSummaryMeta {
    pub(crate) generated_at_epoch: i64,
    pub(crate) window_start_epoch: i64,
    pub(crate) read_lookback_secs: i64,
    /// 集合 A：7 日未读窗口内未读数。
    pub(crate) unread_in_scope: u32,
    /// 集合 B：近 24h inbox 全部邮件数（已读+未读）。
    #[serde(default)]
    pub(crate) recent_24h_count: u32,
    pub(crate) included: u32,
    pub(crate) skipped_no_body: u32,
    pub(crate) batch_count: u32,
    pub(crate) truncated_any: bool,
    pub(crate) message_index: Vec<InboxSummaryMessageRef>,
    /// 旧快照无此字段，须重新生成才能用作缓存。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) cache_scope: Option<InboxSummaryScope>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct InboxSummaryReport {
    pub(crate) title: String,
    pub(crate) overview: String,
    pub(crate) items: Vec<InboxSummaryItem>,
    pub(crate) meta: InboxSummaryMeta,
    /// 脱敏徽标 `applied`/`off`；旧缓存文件无此字段（`None` = 未知）。
    #[serde(default)]
    pub(crate) deid: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct LlmSummaryPayload {
    pub(crate) overview: String,
    #[serde(default)]
    pub(crate) items: Vec<LlmSummaryItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct LlmSummaryItem {
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) detail: String,
    #[serde(default)]
    pub(crate) refs: Vec<String>,
}

pub(crate) struct PreparedMessage {
    pub(crate) r#ref: String,
    pub(crate) envelope: mailbox_core::MessageEnvelope,
    pub(crate) plain: String,
    /// 本地时区偏移秒，用于格式化时间。
    pub(crate) utc_offset_secs: i64,
    /// 脱敏后的整段消息块（脱敏启用时由 `prepare_ai_text` 生成）；
    /// `Some` 时 `format_message_block` 直接返回它，保证「脱敏文本 == 外发文本」。
    #[allow(clippy::struct_field_names, reason = "字段语义即 block 的脱敏版")]
    pub(crate) block_redacted: Option<String>,
}
