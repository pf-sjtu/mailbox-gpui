use super::*;

/// 单批 UID FETCH 上限（偏小以便进度推进、降低单次超时概率）。
pub(crate) const SYNC_BATCH_LIMIT: u32 = 100;
/// 网络操作超时。
pub(crate) const NETWORK_TIMEOUT: Duration = Duration::from_secs(30);
/// 单文件夹同步+对账硬上限，避免 QQ 等慢夹拖死整账户前端 180s 超时。
pub(crate) const FOLDER_SYNC_TIMEOUT: Duration = Duration::from_secs(55);
/// 预算低于此值时不再开始新文件夹（直接留给下一轮，不写失败报告）。
pub(crate) const MIN_FOLDER_BUDGET: Duration = Duration::from_secs(5);
/// 账户同步请求参数。
#[derive(Debug, Clone, Deserialize)]
pub struct AccountSyncRequestDto {
    /// 账户标识。
    pub account_id: String,
    /// 首次同步回溯天数；`None`/`0` 表示不限制（全量 UID 扫描，较重）。默认由前端传 30。
    #[serde(default)]
    pub lookback_days: Option<u32>,
    /// 显式补拉历史（文件夹右键「同步更多历史」）；可与 `lookback_days` 联用。
    #[serde(default)]
    pub history_backfill: bool,
    /// 仅同步指定文件夹；空则同步账户全部文件夹。
    #[serde(default)]
    pub folder_id: Option<String>,
    /// 批量同步指定文件夹集合（自动调度把同账户到期文件夹合并为一个任务，
    /// 复用同一条 IMAP 会话）；与 `folder_id` 互斥，二者皆空时同步全部。
    #[serde(default)]
    pub folder_ids: Option<Vec<String>>,
}

/// 文件夹同步结果报告数据。
#[derive(Debug, Serialize)]
pub struct FolderSyncReportDto {
    /// 文件夹标识。
    pub folder_id: String,
    /// 名称。
    pub name: String,
    /// 新增。
    pub inserted: usize,
    /// 已跳过既有。
    pub skipped_existing: usize,
    /// 是否检测到 IMAP UIDVALIDITY 重置。
    pub uidvalidity_reset: bool,
    /// 该文件夹同步失败时的错误信息；成功为空。
    pub error: Option<String>,
    /// IMAP对账。
    #[serde(skip)]
    pub imap_reconciliation: Option<ImapReconciliationOutcome>,
}

/// IMAP对账结果状态。
#[derive(Debug, Clone, Copy)]
pub enum ImapReconciliationOutcome {
    /// `qresync`。
    Qresync,
    /// `verified`完整。
    VerifiedFull,
    /// `legacy`。
    Legacy,
    /// 已跳过。
    Skipped,
    /// 失败。
    Failed,
}

/// 账户同步结果报告数据。
#[derive(Debug, Serialize)]
pub struct AccountSyncReportDto {
    /// 账户标识。
    pub account_id: String,
    /// 文件夹已同步。
    pub folders_synced: usize,
    /// 总数新增。
    pub total_inserted: usize,
    /// 文件夹。
    pub folders: Vec<FolderSyncReportDto>,
}

/// 邮件正文请求参数。
#[derive(Debug, Deserialize)]
pub struct MessageBodyRequestDto {
    /// 邮件标识。
    pub message_id: String,
    /// 阅读器用于取消尚在排队的请求。旧调用方可以省略。
    #[serde(default)]
    pub request_id: Option<Uuid>,
}

/// 邮件附件数据。
#[derive(Clone, Debug, Serialize)]
pub struct MailAttachmentDto {
    /// 附件序号。
    pub attachment_index: usize,
    /// 文件名。
    pub filename: String,
    /// MIME类型。
    pub mime_type: String,
    /// 大小。
    pub size: u64,
    /// MIME 是否标记为内联资源。
    pub is_inline: bool,
    /// MIME 内容标识（CID）。
    pub content_id: Option<String>,
    /// 已替换到 HTML 的图片标识，供原生阅读器匹配实际通过安全解析的位图。
    #[serde(skip)]
    pub inline_image_key: Option<u64>,
    /// base64 内容；内联图片或超限附件为空串。
    pub content_base64: String,
}

impl MailAttachmentDto {
    /// 同一进程内比较 MIME 附件和渲染文档里的图片内容。
    #[must_use]
    pub fn image_key(bytes: &[u8]) -> u64 {
        use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
        BuildHasherDefault::<DefaultHasher>::new().hash_one(bytes)
    }
}

/// 打开历史 Exchange 缓存时，保留旧正文的原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CharsetRepairFailure {
    /// 系统离线或当前构建禁止网络。
    Offline,
    /// 账户策略禁止按需回源修复。
    ReadOnly,
    /// 账户已停用或需要重新登录。
    AccountUnavailable,
    /// 上一次尝试后仍处于退避期。
    RetryLater,
    /// 回源、解码或发布失败。
    Failed,
}

/// 邮件正文数据。
#[derive(Clone, Debug, Serialize)]
pub struct MessageBodyDto {
    /// 邮件标识。
    pub message_id: String,
    /// 纯文本正文（无文本部分时回退为去标签的原始内容）。
    pub text: String,
    /// HTML 正文，内联 cid 图片已替换为 data: URI，若邮件含 HTML 部分。
    pub html: Option<String>,
    /// HTML 由解析器从纯文本生成，原邮件没有对应的 HTML 版本。
    pub html_synthesized: bool,
    /// 本次是否触发了网络下载（false 表示命中本地缓存）。
    pub downloaded: bool,
    /// 历史编码修复延后或失败时的正文区提示。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub charset_repair_failure: Option<CharsetRepairFailure>,
    /// 附件元数据（含非内联附件的 base64 内容，限大小）。
    pub attachments: Vec<MailAttachmentDto>,
    /// 原始邮件头中可用于回复的结构化地址。不返回原始密送。
    pub reply_headers: Option<ReplyHeadersDto>,
}

/// 原邮件可用于回复的结构化地址。
#[derive(Clone, Debug, Serialize)]
pub struct ReplyHeadersDto {
    /// 可见主收件人。
    pub to: Vec<EmailAddress>,
    /// 可见抄送人。
    pub cc: Vec<EmailAddress>,
    /// 发件人指定的回复地址。
    pub reply_to: Vec<EmailAddress>,
}

/// 账户凭据验证结果。
#[derive(Debug, Serialize)]
pub struct AccountRevalidateDto {
    /// 账户标识。
    pub account_id: String,
    /// 规范化后的状态字符串(`active` / `needs_auth`)。
    pub status: String,
    /// 是否IMAP 验证成功。
    pub imap_ok: bool,
    /// 验证失败原因(无凭据或登录失败);成功为空。
    pub error: Option<String>,
}

/// 文件夹级同步进度（前端 listen `sync://progress`）。
#[derive(Debug, Clone, Serialize)]
pub struct SyncProgressEventDto {
    /// 运行标识。
    #[serde(rename = "runId")]
    pub run_id: Option<String>,
    /// 账户标识。
    pub account_id: String,
    /// 阶段。
    pub phase: String,
    /// 文件夹名称。
    pub folder_name: Option<String>,
    /// 文件夹索引。
    pub folder_index: Option<usize>,
    /// 文件夹总数。
    pub folder_total: Option<usize>,
    /// 当前累计新增邮件数。
    pub inserted_so_far: Option<usize>,
}
