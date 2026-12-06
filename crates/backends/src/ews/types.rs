/// EWS SOAP/Exchange 服务命名空间常量。
pub(crate) const SOAP_NS: &str = "http://schemas.xmlsoap.org/soap/envelope/";
pub(crate) const TYPES_NS: &str = "http://schemas.microsoft.com/exchange/services/2006/types";
pub(crate) const MESSAGES_NS: &str = "http://schemas.microsoft.com/exchange/services/2006/messages";

/// EWS 连接配置（不含凭据）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EwsConnectionConfig {
    /// EWS 端点，如 `https://mail.example.com/EWS/Exchange.asmx`。
    pub endpoint: String,
    /// 请求声明的 Exchange 服务器版本。
    pub server_version: String,
}

impl EwsConnectionConfig {
    /// 用默认服务器版本（`Exchange2013_SP1`）创建。
    #[must_use]
    pub fn new(endpoint: impl Into<String>) -> Self {
        Self {
            endpoint: endpoint.into(),
            server_version: "Exchange2013_SP1".to_owned(),
        }
    }
}

/// 一封 EWS 邮件的最小元数据。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EwsItem {
    /// `ItemId` 的 `Id` 属性。
    pub item_id: String,
    /// `ItemId` 的 `ChangeKey` 属性。
    pub change_key: String,
    /// RFC Message-ID carried across a move.
    pub internet_message_id: Option<String>,
    /// 主题。
    pub subject: String,
    /// 服务端提供的邮件纯文本预览。
    pub preview: Option<String>,
    /// 发件人地址。
    pub from: String,
    /// 是否已读。
    pub is_read: bool,
    /// 是否有附件。
    pub has_attachments: bool,
    /// 接收时间（RFC3339 / EWS DateTime，如 `2023-04-07T07:43:57Z`）。
    pub date_received: String,
}

/// 一个 EWS 文件夹（FindFolder / 预置 distinguished）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EwsFolder {
    /// 稳定本地 path：标准夹为 distinguished 名（`inbox`）；自定义夹为 `ews:{FolderId}`。
    pub path: String,
    /// 展示名。
    pub display_name: String,
    /// SPECIAL-USE 启发式键：inbox/sent/drafts/trash/junk。
    pub special_use: Option<String>,
    /// 服务端 FolderId（若有）。
    pub folder_id: Option<String>,
    /// 父 FolderId（若有）。
    pub parent_folder_id: Option<String>,
    /// FolderClass，如 `IPF.Note`。
    pub folder_class: Option<String>,
    /// 未读计数（若有）。
    pub unread_count: Option<u32>,
    /// 总邮件数（若有）。
    pub total_count: Option<u32>,
}

/// EWS 条目的稳定身份与当前父文件夹。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EwsItemIdentity {
    /// 服务端 `ItemId`。
    pub item_id: String,
    /// 当前 `ChangeKey`。
    pub change_key: String,
    /// 当前父文件夹的服务端 Id。
    pub parent_folder_id: String,
}

/// `GetItem` 正文结果。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EwsBody {
    /// 纯文本（若有）。
    pub text: String,
    /// HTML（若 `BodyType` 为 HTML）。
    pub html: Option<String>,
    /// 原始 Body 字符串（用于落 blob）。
    pub raw: String,
    /// 可见主收件人。
    pub to: Vec<mailbox_core::EmailAddress>,
    /// 可见抄送人。
    pub cc: Vec<mailbox_core::EmailAddress>,
    /// 发件人指定的回复地址。
    pub reply_to: Vec<mailbox_core::EmailAddress>,
}

/// EWS 鉴权方式。
#[derive(Debug, Clone)]
pub enum EwsAuth {
    /// HTTP Basic（用户名/密码）。
    Basic {
        /// 用户名。
        username: String,
        /// 密码。
        password: String,
    },
    /// `OAuth2` Bearer（现代 Exchange Online）。
    Bearer {
        /// access token。
        access_token: String,
    },
}

/// EWS SOAP 网络客户端。
#[derive(Debug, Clone)]
pub struct EwsClient {
    pub(crate) config: EwsConnectionConfig,
    pub(crate) http: reqwest::Client,
    pub(super) preview_support: std::sync::Arc<super::preview::PreviewSupport>,
}
