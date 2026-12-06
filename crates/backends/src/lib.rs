#![allow(clippy::wildcard_imports)]
//! 协议后端抽象与占位实现。

pub mod ews;
pub mod graph;
pub mod imap;
pub mod imap_idle;
pub mod jmap;
pub mod managesieve;
pub mod pop3;
pub mod proxy_tunnel;
pub mod smtp;
pub mod tempmail;

pub use imap::{
    ImapArchiveCopyLookup, ImapMessageIdLookup, ImapRemoteAttachment, ImapRemoteAttachmentList,
    normalize_imap_message_id, single_imap_message_id_header,
};

use async_trait::async_trait;
use mailbox_core::{
    AppResult, EmailAddress, Folder, FolderId, MessageEnvelope, MessageId, ProtocolKind,
};
use serde::{Deserialize, Serialize};

/// 协议后端能力。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BackendCapabilities {
    /// 后端协议。
    pub protocol: ProtocolKind,
    /// 具体能力开关。
    pub features: BackendFeatureSet,
}

/// 后端能力开关集合。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BackendFeatureSet {
    /// 文件夹能力。
    pub folders: FolderCapability,
    /// 标志能力。
    pub flags: FlagCapability,
    /// 移动能力。
    pub move_messages: MoveCapability,
    /// 推送能力。
    pub push: PushCapability,
    /// 发送能力。
    pub send: SendCapability,
}

/// 文件夹能力。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FolderCapability {
    /// 不支持服务端多文件夹。
    None,
    /// 支持服务端多文件夹。
    Server,
}

/// 标志能力。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FlagCapability {
    /// 仅本地标志。
    LocalOnly,
    /// 服务端双向同步。
    Server,
}

/// 邮件移动能力。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MoveCapability {
    /// 不支持。
    None,
    /// 复制后删除回退。
    CopyExpunge,
    /// 原生移动。
    Native,
}

/// 推送能力。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PushCapability {
    /// 轮询。
    Poll,
    /// `IDLE` 或等价推送。
    Realtime,
}

/// 发送能力。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SendCapability {
    /// 不支持发送。
    None,
    /// 支持发送。
    Smtp,
}

/// 邮件后端统一接口。具体 IMAP/SMTP/JMAP/EWS 实现按后续任务接入。
#[async_trait]
pub trait MailBackend: Send + Sync {
    /// 返回能力描述，供上层降级。
    fn capabilities(&self) -> BackendCapabilities;

    /// 列举文件夹。
    async fn list_folders(&self) -> AppResult<Vec<Folder>>;

    /// 拉取某文件夹的信封页。
    async fn fetch_envelopes(
        &self,
        folder_id: FolderId,
        page: u32,
        page_size: u32,
    ) -> AppResult<Vec<MessageEnvelope>>;

    /// 拉取原始 RFC822/MIME 字节；调用方不得将其当作 UTF-8 文本。
    async fn fetch_message_body(&self, message_id: MessageId) -> AppResult<Vec<u8>>;

    /// 变更邮件标志。
    async fn set_flags(&self, message_id: MessageId, patch: FlagPatch) -> AppResult<()>;

    /// 追加邮件到服务端文件夹。
    async fn append_message(
        &self,
        folder_id: FolderId,
        message: OutboundMessage,
    ) -> AppResult<AppendReceipt>;

    /// 移动邮件到目标文件夹。
    async fn move_message(
        &self,
        message_id: MessageId,
        target_folder_id: FolderId,
    ) -> AppResult<MoveReceipt>;

    /// 发送邮件。
    async fn send_message(&self, draft: OutboundMessage) -> AppResult<SendReceipt>;
}

/// 邮件标志变更。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct FlagPatch {
    /// 是否标记已读；`None` 表示不修改。
    pub seen: Option<bool>,
    /// 是否星标；`None` 表示不修改。
    pub flagged: Option<bool>,
    /// 要追加的自定义服务端 keyword，如 `$Junk`。
    #[serde(default)]
    pub custom_keywords: Vec<String>,
    /// 要清除的自定义 keyword，如 `$NotJunk` / `$Junk`。
    #[serde(default)]
    pub remove_custom_keywords: Vec<String>,
}

/// 出站邮件草稿。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OutboundMessage {
    /// 发件人。
    pub from: EmailAddress,
    /// 收件人。
    pub to: Vec<EmailAddress>,
    /// 抄送。
    pub cc: Vec<EmailAddress>,
    /// 密送。
    pub bcc: Vec<EmailAddress>,
    /// 主题。
    pub subject: String,
    /// 纯文本正文。
    pub text_body: String,
    /// 可选 HTML 正文。
    pub html_body: Option<String>,
    /// 普通附件。
    pub attachments: Vec<OutboundAttachment>,
    /// 是否请求已读回执。
    pub request_read_receipt: bool,
    /// 额外自定义头（如 `X-Mailbox-Forwarded`、`Auto-Submitted`），按序写入 MIME。
    #[serde(default)]
    pub extra_headers: Vec<(String, String)>,
}

/// 出站普通附件。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OutboundAttachment {
    /// 文件名。
    pub filename: String,
    /// MIME 类型。
    pub mime_type: String,
    /// 原始内容。
    pub content: Vec<u8>,
}

/// 追加邮件回执。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppendReceipt {
    /// 追加目标文件夹。
    pub folder_id: FolderId,
    /// 服务端返回的 UID；不支持返回时为空。
    pub uid: Option<u64>,
}

/// 移动邮件回执。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct MoveReceipt {
    /// 原本地邮件 ID。
    pub message_id: MessageId,
    /// 目标文件夹。
    pub target_folder_id: FolderId,
    /// 移动后服务端新 UID；不支持返回时为空。
    pub new_uid: Option<u64>,
}

/// 发送回执。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SendReceipt {
    /// RFC Message-ID。
    pub message_id: String,
}

/// 将一封多收件人草稿展开为群发单显草稿。
///
/// 每个输出草稿只保留一个 `To`，并清空 `Cc`/`Bcc`，避免收件人互相可见。
#[must_use]
pub fn expand_bulk_single_recipient(draft: &OutboundMessage) -> Vec<OutboundMessage> {
    draft
        .to
        .iter()
        .chain(draft.cc.iter())
        .chain(draft.bcc.iter())
        .map(|recipient| {
            let mut copy = draft.clone();
            copy.to = vec![recipient.clone()];
            copy.cc.clear();
            copy.bcc.clear();
            copy
        })
        .collect()
}

/// 构造一封自动转发邮件：保留原正文，追加转发标记头用于环路跳数控制。
///
/// `marker_count` 为原邮件已带的转发标记数；新邮件追加一个标记，使再次接收时跳数递增。
#[must_use]
pub fn build_forward_message(
    from: EmailAddress,
    target: EmailAddress,
    original_subject: &str,
    original_body: &str,
) -> OutboundMessage {
    OutboundMessage {
        from,
        to: vec![target],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: format!("Fwd: {original_subject}"),
        text_body: original_body.to_owned(),
        html_body: None,
        attachments: Vec::new(),
        request_read_receipt: false,
        extra_headers: vec![(
            mailbox_core::FORWARD_MARKER_HEADER.to_owned(),
            "1".to_owned(),
        )],
    }
}

/// 构造一封 vacation 自动回复：发往原发件人，带 `Auto-Submitted: auto-replied` 防环。
#[must_use]
pub fn build_vacation_reply(
    from: EmailAddress,
    original_sender: EmailAddress,
    original_subject: &str,
    vacation_body: &str,
) -> OutboundMessage {
    OutboundMessage {
        from,
        to: vec![original_sender],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: format!("Re: {original_subject}"),
        text_body: vacation_body.to_owned(),
        html_body: None,
        attachments: Vec::new(),
        request_read_receipt: false,
        extra_headers: vec![("Auto-Submitted".to_owned(), "auto-replied".to_owned())],
    }
}

pub use ews::{
    EwsAuth, EwsBody, EwsClient, EwsConnectionConfig, EwsFolder, EwsItem, build_copy_item_request,
    build_create_item_save_draft_request, build_create_item_send_request,
    build_delete_item_request, build_find_folder_request, build_find_item_by_folder_id_request,
    build_find_item_request, build_get_item_request, build_mark_read_request,
    build_move_folder_request, build_move_item_request, build_update_item_flags_request,
    distinguished_folder_seeds, heuristic_special_use, is_mail_folder_class,
    parse_copy_item_response, parse_create_item_save_draft_response,
    parse_create_item_send_response, parse_delete_item_response, parse_find_folder_response,
    parse_get_item_body, parse_items_response, parse_move_item_response,
};
pub use graph::{
    GraphAuth, GraphClient, GraphConnectionConfig, GraphMailBackend, build_flag_patch,
    graph_folder_id, graph_message_id, outbound_to_graph_message, parse_folders, parse_messages,
};
pub use imap::{
    AsyncImapClient, FolderCycleOutcome, ImapConnectionConfig, ImapCopyOutcome, ImapEnvelope,
    ImapEnvelopeBatchConsumer, ImapFetchDirective, ImapIdleOutcome, ImapMailboxStatus,
    ImapMoveMethod, ImapMoveOutcome, ImapSession, ImapTextBodyFetch, ImapUidFlags,
    ReconcileFlagsPlan, VerifiedImapReconciliation, VerifiedReconcilePlan, infer_copied_uid,
    plan_imap_move_method, require_imap_uidplus, should_replace_imap_uid,
};
pub use imap_idle::{
    FakeIdlePoll, IdleAssignment, IdleFolderCandidate, IdleReconnectState, IdleRecoveryPlan,
    IdleSyncReason, IdleSyncTrigger, ImapIdlePolicy,
};
pub use jmap::{
    JmapAuth, JmapBackend, JmapBackendAuth, JmapChanges, JmapClient, JmapConnectionConfig,
    JmapEmail, JmapMailbox, JmapMethodCall, JmapRequest, build_email_set_keywords_request,
    build_email_set_mailbox_request, build_email_submission_request, jmap_capabilities,
    jmap_email_to_envelope, jmap_folder_id, jmap_mailbox_to_folder, jmap_message_id, jmap_request,
    method_call, parse_changes_response, parse_email_get_response, parse_email_query_response,
    parse_email_set_response, parse_mailbox_get_response, parse_state_response,
};
pub use managesieve::{
    MANAGESIEVE_PORT, ManageSieveCapabilities, ManageSieveClient, ManageSieveConfig,
    ManageSieveStatus, checkscript_command, parse_capabilities, parse_response_status,
    putscript_command, setactive_command,
};
pub use pop3::{
    Pop3Auth, Pop3Backend, Pop3BackendAuth, Pop3Client, Pop3ConnectionConfig, Pop3MessageMeta,
    Pop3Stat, parse_list_lines, parse_multiline_response_lines, parse_single_line_response,
    parse_uidl_lines, pop3_capabilities,
};
pub use proxy_tunnel::{ProxyTunnelTarget, Socks5Method, connect_target};
pub use smtp::{
    SmtpAuth, SmtpBackend, SmtpBackendAuth, SmtpClient, SmtpConnectionConfig, build_mime_message,
    build_mime_message_with_id, generate_rfc822_message_id,
};

/// 按可选代理 URL 构造 `reqwest` 客户端，供 JMAP/Graph/临时邮箱/OAuth 等 HTTP 后端复用。
///
/// `proxy_url` 由 [`mailbox_core::AccountProxyConfig::proxy_url`] 生成（`http://` 或
/// `socks5://`，可含凭据）。为空则不走代理。
///
/// # Errors
///
/// 当代理 URL 非法或客户端构造失败时返回带不可达分类的网络错误。
pub fn proxied_http_client(proxy_url: Option<&str>) -> AppResult<reqwest::Client> {
    use std::time::Duration;
    // 必须设超时：临时邮箱/JMAP 等否则会无限挂起，前端表现为「正在收信」数分钟无进展。
    // User-Agent：Cloudflare Bot Fight 对「无 UA」会直接 1010；reqwest 默认 UA 多数可过，
    // 显式标成客户端标识更稳，并带 Accept 便于边缘缓存/路由。
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(12))
        .timeout(Duration::from_secs(25))
        // 避免 idle 连接在 current-thread runtime 关机时拖死 drop
        .pool_idle_timeout(Duration::from_secs(5))
        .pool_max_idle_per_host(2)
        .tcp_nodelay(true)
        .user_agent("MailboxDesktop/0.1 (tempmail; +https://github.com/local/mailbox)")
        .default_headers({
            let mut headers = reqwest::header::HeaderMap::new();
            headers.insert(
                reqwest::header::ACCEPT,
                reqwest::header::HeaderValue::from_static("application/json, text/plain, */*"),
            );
            headers
        });
    if let Some(url) = proxy_url.map(str::trim).filter(|url| !url.is_empty()) {
        let proxy = reqwest::Proxy::all(url).map_err(|error| mailbox_core::AppError::Network {
            code: "PROXY_INVALID".to_owned(),
            message: format!("invalid proxy url: {error}"),
            retryable: false,
        })?;
        builder = builder.proxy(proxy);
    }
    builder
        .build()
        .map_err(|error| mailbox_core::AppError::Network {
            code: "PROXY_CLIENT_BUILD_FAILED".to_owned(),
            message: error.to_string(),
            retryable: false,
        })
}

/// 把 `reqwest` 错误归类为带稳定错误码的网络错误；连接/超时（常见于代理不可达）标记为可重试。
#[must_use]
pub fn classify_http_error(context: &str, error: &reqwest::Error) -> mailbox_core::AppError {
    let code = if error.is_connect() || error.is_timeout() {
        "PROXY_OR_HOST_UNREACHABLE"
    } else {
        "HTTP_REQUEST_FAILED"
    };
    mailbox_core::AppError::Network {
        code: code.to_owned(),
        message: format!("{context}: {error}"),
        retryable: error.is_connect() || error.is_timeout(),
    }
}
