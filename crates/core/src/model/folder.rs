use super::*;

/// 特殊文件夹用途。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SpecialUse {
    /// 收件箱。
    Inbox,
    /// 已发送。
    Sent,
    /// 草稿。
    Drafts,
    /// 已删除。
    Trash,
    /// 垃圾邮件。
    Junk,
    /// 归档。
    Archive,
    /// 服务端全邮件视图。
    All,
    /// 服务端星标视图。
    Flagged,
    /// 服务端重要邮件视图。
    Important,
    /// 其他由服务器标识的内置文件夹。
    System,
}

impl SpecialUse {
    /// 稳定小写字符串，用于本地持久化和前端 DTO。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Inbox => "inbox",
            Self::Sent => "sent",
            Self::Drafts => "drafts",
            Self::Trash => "trash",
            Self::Junk => "junk",
            Self::Archive => "archive",
            Self::All => "all",
            Self::Flagged => "flagged",
            Self::Important => "important",
            Self::System => "system",
        }
    }

    /// 从稳定小写字符串解析特殊用途。
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "inbox" => Some(Self::Inbox),
            "sent" => Some(Self::Sent),
            "drafts" => Some(Self::Drafts),
            "trash" => Some(Self::Trash),
            "junk" => Some(Self::Junk),
            "archive" => Some(Self::Archive),
            "all" => Some(Self::All),
            "flagged" => Some(Self::Flagged),
            "important" => Some(Self::Important),
            "system" => Some(Self::System),
            _ => None,
        }
    }
}

/// 文件夹实体。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Folder {
    /// 文件夹 ID。
    pub id: FolderId,
    /// 所属账户。
    pub account_id: AccountId,
    /// 展示名。
    pub name: String,
    /// 服务端路径。
    pub path: String,
    /// 特殊用途。
    pub special_use: Option<SpecialUse>,
    /// 是否订阅。
    pub subscribed: bool,
    /// 父文件夹（侧栏树）；根为 `None`。
    #[serde(default)]
    pub parent_id: Option<FolderId>,
}

/// 文件夹本地元数据：彩色标签、是否仅本地（不映射服务端）、归档子类。
///
/// 与 `Folder` 分表存储，避免改动既有 `Folder` 全部构造点。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct FolderLocalMeta {
    /// 所属文件夹。
    pub folder_id: FolderId,
    /// 彩色标签（如 `#3b82f6`），`None` 为默认色。
    pub color: Option<String>,
    /// 仅本地文件夹：不参与服务端映射与同步。
    pub local_only: bool,
    /// 本地排序覆盖，越小越靠前；`None` 走默认排序。
    pub sort_order: Option<i64>,
}

/// 文件夹同步范围：仅订阅文件夹或全部文件夹。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FolderSyncScope {
    /// 仅同步已订阅文件夹。
    SubscribedOnly,
    /// 同步全部文件夹。
    All,
}

impl FolderSyncScope {
    /// 稳定小写字符串。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SubscribedOnly => "subscribed_only",
            Self::All => "all",
        }
    }

    /// 从字符串解析。
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "subscribed_only" => Some(Self::SubscribedOnly),
            "all" => Some(Self::All),
            _ => None,
        }
    }
}

/// IMAP 配额（来自 `GETQUOTAROOT`/`QUOTA`，单位以服务端资源名计）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FolderQuota {
    /// 配额根名称。
    pub root: String,
    /// 资源名（通常为 `STORAGE`，单位 KiB）。
    pub resource: String,
    /// 当前用量。
    pub usage: u64,
    /// 配额上限；`0` 表示服务端未限制。
    pub limit: u64,
}

impl FolderQuota {
    /// 是否已超额。
    #[must_use]
    pub const fn over_quota(&self) -> bool {
        self.limit > 0 && self.usage >= self.limit
    }

    /// 使用率百分比（0-100，limit 为 0 时返回 `None`）。
    #[must_use]
    pub fn usage_percent(&self) -> Option<u8> {
        if self.limit == 0 {
            return None;
        }
        let pct = self.usage.saturating_mul(100) / self.limit;
        Some(u8::try_from(pct.min(100)).unwrap_or(100))
    }
}
