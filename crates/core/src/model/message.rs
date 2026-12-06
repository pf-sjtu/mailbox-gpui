use super::*;

/// 本地登记的临时邮箱地址（用完即弃）。地址级 JWT 存 keyring，不落该结构。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TempMailLocalAddress {
    /// 本地 ID。
    pub id: TempMailAddressId,
    /// 完整邮箱地址。
    pub address: String,
    /// 所属域名。
    pub domain: String,
    /// 服务端地址数字 ID（用于 admin 删除），未知为 `None`。
    pub remote_id: Option<i64>,
    /// 用户备注标签。
    pub label: Option<String>,
    /// 创建时间（Unix 秒）。
    pub created_epoch_secs: i64,
}

/// 虚拟/智能文件夹：保存一条搜索查询，跨账户聚合，结果不落库。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedSearch {
    /// 保存搜索 ID。
    pub id: SavedSearchId,
    /// 展示名。
    pub name: String,
    /// 限定账户；`None` 表示跨全部账户聚合。
    pub account_id: Option<AccountId>,
    /// 搜索查询串（与 `search_query` 同语法）。
    pub query: String,
    /// 彩色标签。
    pub color: Option<String>,
    /// 排序值，越小越靠前。
    pub sort_order: i64,
}

/// 列表页使用的邮件信封。
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MessageEnvelope {
    /// 本地邮件 ID。
    pub id: MessageId,
    /// 所属账户。
    pub account_id: AccountId,
    /// 所属文件夹。
    pub folder_id: FolderId,
    /// 发件人。
    pub from: EmailAddress,
    /// 主题。
    pub subject: String,
    /// 摘要。
    pub snippet: String,
    /// 是否已读。
    pub seen: bool,
    /// 是否星标。
    pub flagged: bool,
    /// 是否本地置顶。
    pub pinned: bool,
    /// 是否有附件。
    pub has_attachment: bool,
    /// 邮件日期（IMAP INTERNALDATE，epoch 秒）；旧数据或未取到时为空。
    pub date_epoch: Option<i64>,
    /// 持久化会话 ID（优先按 References/In-Reply-To 归并）；为空时由展示层回退计算。
    #[serde(default)]
    pub thread_id: Option<ThreadId>,
    /// RFC 5322 `Message-ID` 头。
    #[serde(default)]
    pub rfc_message_id: Option<String>,
    /// RFC 5322 `In-Reply-To` 头。
    #[serde(default)]
    pub in_reply_to: Option<String>,
    /// 延后提醒到期时间（Unix 秒）；未延后时为空。
    #[serde(default)]
    pub snoozed_until_epoch: Option<i64>,
    /// 智能分类主桶（如 primary / updates / promotions / social）。
    #[serde(default)]
    pub category_bucket: Option<String>,
    /// 智能分类子类型（如 otp / bill / receipt / shipping）。
    #[serde(default)]
    pub sub_kind: Option<String>,
    /// 自动提取的验证码或取件码。
    #[serde(default)]
    pub extracted_code: Option<String>,
    /// 发件人是否命中 VIP 联系人。
    #[serde(default)]
    pub is_vip: bool,
}

/// 邮件列表展示模式。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ThreadingMode {
    /// 逐封平铺。
    Flat,
    /// 会话线程聚合。
    Conversation,
}

impl ThreadingMode {
    /// 从稳定字符串解析展示模式。
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "flat" => Some(Self::Flat),
            "conversation" | "thread" | "threading" => Some(Self::Conversation),
            _ => None,
        }
    }
}

/// 列表页使用的会话摘要。
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ThreadSummary {
    /// 本地会话 ID。
    pub thread_id: ThreadId,
    /// 所属账户。
    pub account_id: AccountId,
    /// 归一化后的展示主题。
    pub subject: String,
    /// 会话内邮件数量。
    pub message_count: u32,
    /// 最新邮件 ID。
    pub latest_message_id: MessageId,
    /// 最新邮件所在文件夹。
    pub latest_folder_id: FolderId,
    /// 最新摘要。
    pub latest_snippet: String,
    /// 未读数量。
    pub unread_count: u32,
    /// 任一邮件含附件。
    pub has_attachment: bool,
    /// 任一邮件被置顶。
    pub pinned: bool,
}

/// 归一化会话主题，去除常见回复/转发前缀。
#[must_use]
pub fn normalize_thread_subject(subject: &str) -> String {
    let mut value = subject.trim().to_owned();
    loop {
        let trimmed = value.trim_start();
        let lower = trimmed.to_ascii_lowercase();
        let next = ["re:", "fw:", "fwd:"]
            .iter()
            .find(|prefix| lower.starts_with(**prefix))
            .map(|prefix| trimmed[prefix.len()..].trim_start())
            .or_else(|| {
                ["回复:", "转发:", "答复:"]
                    .iter()
                    .find_map(|prefix| trimmed.strip_prefix(prefix).map(str::trim_start))
            });
        if let Some(next) = next {
            value = next.to_owned();
        } else {
            break;
        }
    }
    if value.trim().is_empty() {
        "(no subject)".to_owned()
    } else {
        value.trim().to_owned()
    }
}

/// 计算本地启发式线程 ID。
#[must_use]
pub fn compute_thread_id(account_id: AccountId, subject: &str, participant_hint: &str) -> ThreadId {
    let key = format!(
        "{}\n{}\n{}",
        account_id,
        normalize_thread_subject(subject).to_ascii_lowercase(),
        participant_hint.trim().to_ascii_lowercase()
    );
    Uuid::new_v5(&Uuid::NAMESPACE_OID, key.as_bytes())
}

/// 本地邮件与 IMAP mailbox UID 的稳定映射。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImapMessageUid {
    /// 所属账户。
    pub account_id: AccountId,
    /// 所属本地文件夹。
    pub folder_id: FolderId,
    /// 本地邮件 ID。
    pub message_id: MessageId,
    /// IMAP `UIDVALIDITY`。
    pub uid_validity: u64,
    /// IMAP `UID`。
    pub uid: u32,
}

/// 文件夹级 IMAP 同步状态。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImapFolderState {
    /// 文件夹 ID。
    pub folder_id: FolderId,
    /// IMAP `UIDVALIDITY`。
    pub uid_validity: Option<u64>,
    /// IMAP `UIDNEXT`。
    pub uid_next: Option<u64>,
    /// IMAP `HIGHESTMODSEQ`。
    pub highest_modseq: Option<u64>,
    /// 持久化 cursor JSON，供 3.4/3.5 增量同步恢复。
    pub cursor_json: String,
    /// 可选错误 JSON。
    pub error_json: Option<String>,
}

/// 本地邮件与 JMAP `Email` id 的稳定映射。
///
/// JMAP 没有 IMAP 的 `UIDVALIDITY`/`UID` 二元组，`Email` id 在账户内即唯一，
/// 因此映射键是账户 + email id；`folder_id` 记录当前所属本地文件夹。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JmapMessageMapping {
    /// 所属账户。
    pub account_id: AccountId,
    /// 所属本地文件夹（对应 JMAP mailbox）。
    pub folder_id: FolderId,
    /// 本地邮件 ID。
    pub message_id: MessageId,
    /// JMAP `Email` id。
    pub email_id: String,
}

/// 账户级 JMAP 同步状态。
///
/// JMAP 的 `Email/changes`、`Mailbox/changes` 以账户级 state 字符串为游标，
/// 因此与 IMAP 的文件夹级 `UIDNEXT` 不同，这里按账户保存两类 state。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JmapAccountState {
    /// 所属账户。
    pub account_id: AccountId,
    /// 最近一次 `Mailbox` 对象集合的 state。
    pub mailbox_state: Option<String>,
    /// 最近一次 `Email` 对象集合的 state。
    pub email_state: Option<String>,
    /// 可选错误 JSON。
    pub error_json: Option<String>,
}
