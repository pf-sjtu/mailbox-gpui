//! 工作区状态和进程内服务边界。

pub mod actions_bridge;
pub mod folder_presentation;
pub(crate) mod native_preferences;

use mailbox_service::{
    dtos::{AccountDto, AppConfigDto, FolderDto, MessageEnvelopeDto, SavedSearchDto},
    sync_commands::SyncProgressEventDto,
};
use std::collections::{HashMap, HashSet};

/// 使早于切换或锁定发起的异步结果失效。
#[derive(Default)]
pub struct Generation(u64);

impl Generation {
    /// 开始一个新请求或使旧请求失效。
    pub fn advance(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(1);
        self.0
    }

    /// 当前代次。
    #[must_use]
    pub const fn current(&self) -> u64 {
        self.0
    }

    /// 检查结果是否属于当前请求。
    #[must_use]
    pub const fn accepts(&self, received: u64) -> bool {
        self.0 == received
    }
}

/// 邮件主列表的作用域。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum MailScope {
    /// 统一收件箱。
    #[default]
    Inbox,
    /// 特定文件夹。
    Folder(String),
    /// 全部账户或指定账户的保存搜索。
    Saved(Option<String>),
    /// 已安排发送和待确认的发件。
    Outbox,
    /// 尚未到期的稍后处理邮件。
    Snoozed,
}

/// 邮件标志快筛。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum QuickFilter {
    /// 所有。
    #[default]
    All,
    /// 未读。
    Unread,
    /// 星标。
    Starred,
    /// 有附件。
    Attachment,
}

impl QuickFilter {
    /// 判断一行是否满足快筛。
    #[must_use]
    pub const fn matches(self, row: &MessageEnvelopeDto) -> bool {
        match self {
            Self::All => true,
            Self::Unread => !row.seen,
            Self::Starred => row.flagged,
            Self::Attachment => row.has_attachment,
        }
    }
}

/// 已提交的查询与作用域。
#[derive(Clone, Default, Eq, PartialEq)]
pub struct MailQuery {
    /// 数据来源。
    pub scope: MailScope,
    /// 快筛条件。
    pub quick: QuickFilter,
    /// 服务端分类。
    pub category: Option<&'static str>,
    pub(crate) search: String,
}

impl MailQuery {
    /// 保留高级搜索原语，只裁掉首尾空白。
    pub fn submit(&mut self, text: &str) {
        text.trim().clone_into(&mut self.search);
    }

    /// 返回已提交的搜索词。
    #[must_use]
    pub fn search_text(&self) -> Option<&str> {
        (!self.search.is_empty()).then_some(&self.search)
    }
}

/// 可由工作区扩展只读访问的邮箱快照。
#[derive(Default)]
pub struct MailState {
    /// 真实账户。
    pub accounts: Vec<AccountDto>,
    /// 账户下的文件夹。
    pub folders: HashMap<String, Vec<FolderDto>>,
    /// 按文件夹统计的未读数。
    pub unread: HashMap<String, u64>,
    /// 持久保存的搜索。
    pub saved: Vec<SavedSearchDto>,
    /// 已加载页按邮件标识索引的标签。
    pub labels: HashMap<String, Vec<String>>,
    /// 当前页集合。
    pub messages: Vec<MessageEnvelopeDto>,
    /// 用于批量操作的独立选择。
    pub checked: HashSet<String>,
    /// 每账户同步进度。
    pub sync: HashMap<String, SyncProgressEventDto>,
    /// 每账户最近的同步错误。
    pub sync_errors: HashMap<String, String>,
    /// 最近同步范围，按账户保存。
    pub sync_coverage: HashMap<String, mailbox_service::runtime::SyncCoverage>,
    /// 导航加载错误。
    pub navigation_error: Option<String>,
    /// 当前配置能力。
    pub config: Option<AppConfigDto>,
}

impl MailState {
    /// 统一收件箱仅累加明确标记为 Inbox 的文件夹。
    #[must_use]
    pub fn inbox_unread(&self) -> u64 {
        self.folders
            .values()
            .flatten()
            .filter(|folder| folder.special_use.as_deref() == Some("inbox"))
            .filter_map(|folder| self.unread.get(&folder.folder_id))
            .fold(0_u64, |total, unread| total.saturating_add(*unread))
    }

    /// 锁定时一次清空会在界面上暴露邮件信息的快照。
    pub fn clear_sensitive(&mut self) {
        let config = self.config.take();
        *self = Self {
            config,
            ..Self::default()
        };
    }
}
