use super::*;

/// 按账户解析后端实例的工厂。
pub trait BackendResolver: Send + Sync {
    /// 返回某账户的 `MailBackend`；不可用时返回 `None`（该操作回放将失败重试）。
    fn backend_for(&self, account_id: Uuid) -> Option<Arc<dyn MailBackend>>;
}

/// 经 `MailBackend` 派发消息级写回的 outbox 执行器。
///
/// 消息级动作（Move/Copy/SetFlags/Delete/AppendDraft）经 `MailBackend` 写回；
/// `Send` 由独立 SMTP/EmailSubmission 路径处理，此处视为已完成（不重复发送）；
/// 文件夹级服务端操作经具备文件夹 CRUD 的后端处理，当前 `MailBackend` 未含该接口，
/// 返回结构化错误保留 pending，待文件夹 CRUD 接口接入。
pub struct BackendOutboxExecutor<R: BackendResolver> {
    pub(crate) resolver: R,
}
