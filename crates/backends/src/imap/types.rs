use super::*;

/// 列表/增量同步用 FETCH 项：不含 BODYSTRUCTURE。
///
/// 部分服务端（尤其 QQ 邮箱历史邮件）的 BODYSTRUCTURE 或畸形 ENVELOPE 会让
/// `imap-proto` 在解析整批 `* n FETCH` 时失败，错误形如
/// `io: Error(... TakeWhile1) during parsing of "* 461 FETCH ..."`，
/// 并连带中断整批 UID 范围。RFC822.SIZE 用于选择正文加载路径。
pub(crate) const ENVELOPE_FETCH_ITEMS: &str = "(UID FLAGS INTERNALDATE ENVELOPE RFC822.SIZE)";
/// `async-imap` 的响应缓冲上限。完整正文响应另含 FETCH 框架，不能读取达到此值的 MIME。
pub const IMAP_FULL_BODY_BUFFER_LIMIT: u64 = 512 * 1024 * 1024;
/// 每个 IMAP 协议阶段的硬 deadline；超时 future 被 drop，底层 session 随之关闭。
pub(crate) const IMAP_COMMAND_DEADLINE: Duration = Duration::from_secs(30);

/// IMAP 账号连接配置。密码与 token 不应放入该结构。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImapConnectionConfig {
    /// 所属账户。
    pub account_id: AccountId,
    /// IMAP 服务器主机。
    pub host: String,
    /// IMAP 服务器端口。
    pub port: u16,
    /// 连接加密方式。
    pub security: SocketSecurity,
    /// 连接超时。
    pub timeout: Duration,
}

/// 远端 IMAP 邮件信封的最小元数据。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImapEnvelope {
    /// 所属 mailbox 路径。
    pub mailbox: String,
    /// IMAP UID。
    pub uid: u32,
    /// 是否已读。
    pub seen: bool,
    /// 是否星标。
    pub flagged: bool,
    /// 服务端原始主题，后续会由 `mail-parser` 完整解析 MIME。
    pub subject: Option<String>,
    /// 发件人显示名（RFC 2047 解码后）。
    pub from_display_name: Option<String>,
    /// 发件人邮箱地址。
    pub from_address: Option<String>,
    /// 是否含附件。列表同步默认不拉 BODYSTRUCTURE，此时为 false；打开正文时再判定。
    pub has_attachment: bool,
    /// RFC5322 邮件传输大小。服务端没有返回时为空。
    #[serde(default)]
    pub wire_size: Option<u64>,
    /// 邮件时间（epoch 秒）：优先服务器 INTERNALDATE，邮件头 Date 兜底。
    pub date_epoch: Option<i64>,
    /// RFC 5322 `Message-ID`（来自 IMAP `ENVELOPE`）。
    #[serde(default)]
    pub rfc_message_id: Option<String>,
    /// RFC 5322 `In-Reply-To`（来自 IMAP `ENVELOPE`）。
    #[serde(default)]
    pub in_reply_to: Option<String>,
}

/// 单 UID「仅文本正文」拉取结果（AI 分级流水线用）。
///
/// `raw` 为可交给 `mail-parser` 的 RFC 822 字节：无附件且体积小时是原始全量
/// `BODY[]`（`partial=false`）；否则是剥离附件/图片后合成的
/// `multipart/alternative`（`partial=true`，只含 text/plain、text/html 叶子）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImapTextBodyFetch {
    /// IMAP UID。
    pub uid: u32,
    /// 同一选箱会话中，此 UID 返回的完整 RFC822 传输大小；服务端缺失时为空。
    pub wire_size: Option<u64>,
    /// 拉取到的原始/合成 RFC 822 字节；失败为 `None`。
    pub raw: Option<Vec<u8>>,
    /// `true` 表示合成体（附件等已剥离）。
    pub partial: bool,
    /// 由 `BODYSTRUCTURE` 判定的是否含附件。
    pub has_attachment: bool,
    /// 单 UID 级失败原因；不影响同批其他 UID。
    pub error: Option<String>,
}

/// 会话内 `EXAMINE` 完成后由消费器给出的拉取指令。
///
/// 单会话同步（`visit_folder_envelopes`）根据该指令决定拉取形态；
/// 旧的 `visit_uid_range_envelopes` / `visit_search_since_envelopes` 入口
/// 拉取计划已由调用方固定，忽略指令仅把 `begin` 当作状态校验钩子。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImapFetchDirective {
    /// 不拉取任何信封（本地游标已覆盖远端）。
    Skip,
    /// `UID FETCH start_uid:*` 增量拉取到邮箱尾部（`UIDNEXT-1`）。
    UidTail {
        /// 起始 UID（含）。
        start_uid: u32,
    },
    /// `UID SEARCH SINCE <imap_date>` 命中后分批拉取信封。
    SinceDays {
        /// IMAP 日期（如 `10-Mar-2026`）。
        imap_date: String,
        /// 只保留最新 N 个命中 UID；`None` 不截断。
        max_uids: Option<usize>,
    },
}

/// 远端 IMAP UID 的标准 flag 状态。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImapUidFlags {
    /// 所属 mailbox 路径。
    pub mailbox: String,
    /// IMAP UID。
    pub uid: u32,
    /// 是否已读。
    pub seen: bool,
    /// 是否星标。
    pub flagged: bool,
}

/// IMAP mailbox 只读状态。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImapMailboxStatus {
    /// 邮件总数。
    pub exists: u32,
    /// IMAP `UIDVALIDITY`。
    pub uid_validity: Option<u64>,
    /// IMAP `UIDNEXT`。
    pub uid_next: Option<u64>,
    /// IMAP `HIGHESTMODSEQ`。
    pub highest_modseq: Option<u64>,
}

/// 单次 IMAP IDLE 等待结果。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum ImapIdleOutcome {
    /// 服务端推送了 mailbox 状态变化，调用方应触发增量同步。
    Notified,
    /// 等待超时，调用方应续约或进入 fake-idle 轮询。
    Timeout,
}

/// IMAP 移动一封 UID 邮件时实际采用的方法。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ImapMoveMethod {
    /// RFC 6851 `UID MOVE`。
    UidMove,
    /// `UID COPY` + `UID STORE +FLAGS.SILENT (\Deleted)` + `UID EXPUNGE`。
    CopyUidExpunge,
}

/// IMAP UID 移动结果。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImapMoveOutcome {
    /// 实际采用的方法。
    pub method: ImapMoveMethod,
    /// 目标 mailbox 的新 UID。无 COPYUID 时由 `UIDNEXT` 差分推断。
    pub new_uid: Option<u64>,
    /// 目标 mailbox 的 `UIDVALIDITY`（MOVE 后 EXAMINE）。
    pub uid_validity: Option<u64>,
}

/// IMAP UID 复制结果。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImapCopyOutcome {
    /// 目标 mailbox 的新 UID。无 COPYUID 时由 `UIDNEXT` 差分推断。
    pub new_uid: Option<u32>,
    /// 目标 mailbox 的 `UIDVALIDITY`（COPY 后 EXAMINE）。
    pub uid_validity: Option<u64>,
}

/// 已认证 IMAP 会话句柄；`pub` 供 sync 层在同一账户的多个文件夹间复用。
pub type ImapSession = async_imap::Session<CompatTlsStream>;

/// 同会话对账计划：信封拉取完成后由消费器给出要回拉 FLAGS 的本地 UID 与可选 modseq。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconcileFlagsPlan {
    /// 本地已有映射的 UID（供 `UID FETCH FLAGS`）。
    pub uids: Vec<u32>,
    /// CONDSTORE `CHANGEDSINCE` modseq；`None` 表示不拉增量。
    pub changed_since: Option<u64>,
}

/// 生产会话的对账基线。缺少可信 MODSEQ 时要求完整快照。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerifiedReconcilePlan {
    /// 已经随 FLAGS 和远端删除整体提交过的 MODSEQ。
    pub since: Option<u64>,
}

/// 单会话例行同步周期结果：`EXAMINE` 状态 + 全量 flags + 可选 `CHANGEDSINCE` 增量。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderCycleOutcome {
    /// `EXAMINE` 得到的 mailbox 状态。
    pub status: ImapMailboxStatus,
    /// 本地 UID 的全量 FLAGS（删除检测用）；未做对账拉取时为空。
    pub all_flags: Vec<ImapUidFlags>,
    /// `CHANGEDSINCE` 增量 FLAGS（flag 回放用）；未拉取时为 `None`。
    pub changed_flags: Option<Vec<ImapUidFlags>>,
    /// 实际网络会话已验证的成员快照或明确 UID 增量。
    pub verified_reconciliation: Option<VerifiedImapReconciliation>,
}

/// 经过完整 tagged 回复验证的 IMAP 对账数据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifiedImapReconciliation {
    /// 指定 UID 上界内的完整成员和标准标记。
    Full {
        /// 本轮 EXAMINE 的 UIDNEXT 减一。
        upper: u32,
        /// 已验证的成员与标记。
        flags: Vec<ImapUidFlags>,
    },
    /// 服务器明确报告的删除和标记新值。
    Delta {
        /// 不展开的 UID 删除区间。
        vanished: Vec<std::ops::RangeInclusive<u32>>,
        /// 修改过标准标记的消息。
        flags: Vec<ImapUidFlags>,
    },
}

/// 最小 FETCH：畸形 ENVELOPE 时仍可拿到 UID/FLAGS/日期，避免整批同步失败。
/// 附带 `BODY.PEEK[HEADER]`：ENVELOPE 不可解析时仍能从原始 `Date:` 头取
/// 真实发信时间（`INTERNALDATE` 是服务端投递时间，与 `Date:` 不是同一概念）。
pub(crate) const MINIMAL_FETCH_ITEMS: &str =
    "(UID FLAGS INTERNALDATE RFC822.SIZE BODY.PEEK[HEADER])";
