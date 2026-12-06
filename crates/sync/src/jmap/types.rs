use super::*;

/// 单批 `Email/query` 拉取上限。
pub const DEFAULT_JMAP_QUERY_LIMIT: u32 = 200;

/// 单 mailbox 初次/全量 email 同步请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JmapFolderSyncRequest<'a> {
    /// 账户 ID。
    pub account_id: AccountId,
    /// JMAP mailbox（含服务端 id），用于 `Email/query` 与本地 folder 派生。
    pub mailbox: &'a JmapMailbox,
    /// 单批 `Email/query` 上限。
    pub query_limit: u32,
}

/// 文件夹同步结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JmapMailboxSyncReport {
    /// 本次 upsert 的本地文件夹。
    pub folders: Vec<Folder>,
}

/// 单 mailbox email 全量同步结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JmapEmailSyncReport {
    /// 本次入库的新邮件数量。
    pub inserted: usize,
    /// 本次跳过的已缓存 email 数量。
    pub skipped_existing: usize,
    /// 同步后持久化的 `Email` state。
    pub email_state: String,
}

/// `Email/changes` 增量同步结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JmapChangesReport {
    /// 新建并入库的邮件数量。
    pub created: usize,
    /// 更新并回放标志的邮件数量。
    pub updated: usize,
    /// 服务端删除并清理本地的邮件数量。
    pub destroyed: usize,
    /// 增量后的新 state；`cannotCalculateChanges` 时为空。
    pub new_state: String,
    /// 是否需要全量重新同步。
    pub cannot_calculate_changes: bool,
}
