use super::*;

/// 单批 UID FETCH 上限。
pub const DEFAULT_IMAP_BATCH_LIMIT: u32 = 100;

/// IMAP 凭据输入。调用者负责从 keyring 读取，不应持久化本结构。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImapAuth<'a> {
    /// 登录用户名。
    pub username: &'a str,
    /// 密码、授权码或 OAuth access token。
    pub secret: &'a str,
    /// 凭据类型。
    pub secret_kind: ImapAuthKind,
}

/// 单文件夹同步请求。
#[derive(Debug, Clone)]
pub struct ImapFolderSyncRequest<'a> {
    /// 账户 ID。
    pub account_id: AccountId,
    /// 文件夹元数据。
    pub folder: &'a Folder,
    /// 鉴权。
    pub auth: ImapAuth<'a>,
    /// 单批拉取上限。
    pub batch_limit: u32,
    /// 首次同步（无本地游标 / UIDVALIDITY 重置）只拉最近 N 天；`None` 或 `0` 表示不限天数。
    pub initial_lookback_days: Option<u32>,
    /// 为 true 时按 `initial_lookback_days` 回溯补拉历史（不前移/破坏已有 `uid_next` 游标语义外的部分）。
    pub history_backfill: bool,
    /// 可选 blob 根目录：删除本地邮件时同步清理无引用文件。
    pub blob_dir: Option<&'a Path>,
    /// 网络往返后若返回 true，则停止写入本地（应用锁定）。
    pub cancelled: Option<fn() -> bool>,
}

pub(crate) fn abort_if_cancelled(request: &ImapFolderSyncRequest<'_>) -> AppResult<()> {
    if request.cancelled.is_some_and(|cancelled| cancelled()) {
        return Err(AppError::validation(
            "APP_LOCKED",
            "sync cancelled because the app is locked",
        ));
    }
    Ok(())
}

/// 单次同步结果。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImapSyncReport {
    /// 本次入库的新邮件数量。
    pub inserted: usize,
    /// 本次跳过的已缓存 UID 数量。
    pub skipped_existing: usize,
    /// 是否因 UIDVALIDITY 变化触发重建模式。
    pub uidvalidity_reset: bool,
    /// 同步后的游标。
    pub state: ImapFolderState,
}

/// 已提交的、经共享会话验证的 IMAP 对账模式。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VerifiedReconcileMode {
    /// 完整 UID/FLAGS 快照。
    Full,
    /// QRESYNC 服务器删除与 FLAGS 增量。
    Qresync,
}

/// 单次 IMAP 对账结果。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImapReconcileReport {
    /// 因服务端 UID 消失而删除的本地消息数。
    pub deleted: usize,
    /// 写回本地缓存的 flag 行数。
    pub flags_replayed: usize,
    /// 是否使用了 CONDSTORE `CHANGEDSINCE` 或 QRESYNC flag 增量路径。
    pub condstore_replayed: bool,
    /// 只有经共享会话验证并提交的路径才记录此值。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_mode: Option<VerifiedReconcileMode>,
    /// 对账后的游标。
    pub state: ImapFolderState,
}

/// `MailBackend` 适配器持有的 IMAP 鉴权材料。
///
/// 调用者负责从 keyring 读取并注入；本结构只用于运行期，不应序列化或入库。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImapBackendAuth {
    /// 登录用户名。
    pub username: String,
    /// 密码、授权码或 OAuth access token。
    pub secret: String,
    /// 凭据类型。
    pub secret_kind: ImapAuthKind,
}
