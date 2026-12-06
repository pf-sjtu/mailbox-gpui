use super::*;

/// 消费一个受限大小的信封批次。
///
/// 该接口让上层在同一个 IMAP 会话内逐批提交本地存储，而无需先把整个
/// mailbox 的信封积累在内存中。
#[async_trait::async_trait]
pub trait ImapEnvelopeBatchConsumer: Send {
    /// 会话已 `EXAMINE` 后的状态钩子；返回本批要执行的拉取指令。
    ///
    /// 旧区间/搜索入口忽略返回值；默认实现返回 `Skip`，调用方按需解释。
    async fn begin(&mut self, _status: &ImapMailboxStatus) -> AppResult<ImapFetchDirective> {
        Ok(ImapFetchDirective::Skip)
    }

    /// 历史搜索可能跨轮重复命中已提交邮件，允许消费者在 FETCH 前按当前 epoch 去重。
    async fn retain_missing_history_uids(&mut self, _uids: &mut Vec<u32>) -> AppResult<()> {
        Ok(())
    }

    /// 消费一个已按 UID 拉取的批次。
    async fn consume(&mut self, envelopes: Vec<ImapEnvelope>) -> AppResult<()>;

    /// 信封拉取完成后、同会话上的对账计划。
    ///
    /// 返回 `Some(plan)` 时调用方在同会话回拉 `plan.uids` 的 FLAGS（含可选
    /// `CHANGEDSINCE`）；`None` 表示本夹跳过对账（如 `UIDVALIDITY` 重置、Junk/Trash）。
    async fn reconcile_plan(&mut self) -> AppResult<Option<ReconcileFlagsPlan>> {
        Ok(None)
    }

    /// 生产会话的对账计划，避免为 QRESYNC 读出整个本地 UID 列表。
    ///
    /// # Errors
    ///
    /// 本地对账取消或无法确认基线时可能返回错误。
    fn verified_reconcile_plan(&mut self) -> AppResult<Option<VerifiedReconcilePlan>> {
        Ok(None)
    }
}
