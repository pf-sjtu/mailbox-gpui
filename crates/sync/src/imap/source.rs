use super::*;

/// IMAP 网络源抽象，生产实现包一层 `AsyncImapClient`，测试用 fake。
#[async_trait]
pub trait ImapSource: Send + Sync {
    /// 获取 mailbox 状态。
    async fn examine(&self, auth: &ImapAuth<'_>, mailbox: &str) -> AppResult<ImapMailboxStatus>;

    /// 拉取 UID 范围内的信封。
    async fn fetch_uid_envelopes(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        uid_start: u32,
        uid_end: u32,
    ) -> AppResult<Vec<ImapEnvelope>>;

    /// 拉取一个可提交的小批 UID 信封。
    ///
    /// 保留默认实现让既有 fake source 无需修改；生产 source 可覆盖以复用会话。
    async fn fetch_uid_envelope_batch(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        uid_start: u32,
        uid_end: u32,
    ) -> AppResult<Vec<ImapEnvelope>> {
        self.fetch_uid_envelopes(auth, mailbox, uid_start, uid_end)
            .await
    }

    /// 按 UID 列表拉取信封（`1,2,5:10` 形态由实现拼装）。
    async fn fetch_uid_list_envelopes(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        uids: &[u32],
    ) -> AppResult<Vec<ImapEnvelope>>;

    /// `UID SEARCH SINCE`，返回升序 UID。
    async fn uid_search_since(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        since_imap_date: &str,
    ) -> AppResult<Vec<u32>>;

    /// 拉取 UID 范围内的标准 flag。
    async fn fetch_uid_flags(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        uid_start: u32,
        uid_end: u32,
        changed_since: Option<u64>,
    ) -> AppResult<Vec<ImapUidFlags>>;

    /// 按 UID 列表拉 FLAGS（对账专用，O(本地缓存)）。
    async fn fetch_uid_list_flags(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        uids: &[u32],
        changed_since: Option<u64>,
    ) -> AppResult<Vec<ImapUidFlags>>;

    /// **单连接** SEARCH SINCE + 分批 FETCH 信封。
    ///
    /// `max_uids`：`None` 不截断；`Some(n)` 只取最新 n 个 UID（例行同步防 QQ 等回过大结果集）。
    async fn search_since_and_fetch_envelopes(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        since_imap_date: &str,
        batch_limit: u32,
        max_uids: Option<usize>,
    ) -> AppResult<(ImapMailboxStatus, Vec<ImapEnvelope>)>;

    /// **单连接** 区间分批 FETCH 信封。
    async fn fetch_uid_range_envelopes_chunked(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        uid_start: u32,
        uid_end: u32,
        batch_limit: u32,
    ) -> AppResult<Vec<ImapEnvelope>>;

    /// 在一个逻辑拉取中逐批交付信封。生产 IMAP 实现复用同一连接；默认实现
    /// 保持 fake source 的兼容性。
    async fn visit_uid_range_envelopes(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        uid_start: u32,
        uid_end: u32,
        batch_limit: u32,
        consumer: &mut dyn ImapEnvelopeBatchConsumer,
    ) -> AppResult<()> {
        let mut next = uid_start;
        let batch = batch_limit.clamp(1, DEFAULT_IMAP_BATCH_LIMIT);
        while next <= uid_end {
            let end = next.saturating_add(batch).saturating_sub(1).min(uid_end);
            consumer
                .consume(
                    self.fetch_uid_envelope_batch(auth, mailbox, next, end)
                        .await?,
                )
                .await?;
            if end == u32::MAX {
                break;
            }
            next = end.saturating_add(1);
        }
        Ok(())
    }

    /// 在一个逻辑拉取中 SEARCH SINCE 并逐批交付信封。
    async fn visit_search_since_envelopes(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        since_imap_date: &str,
        batch_limit: u32,
        max_uids: Option<usize>,
        consumer: &mut dyn ImapEnvelopeBatchConsumer,
    ) -> AppResult<ImapMailboxStatus> {
        let (status, mut rows) = self
            .search_since_and_fetch_envelopes(auth, mailbox, since_imap_date, batch_limit, max_uids)
            .await?;
        let _directive = consumer.begin(&status).await?;
        let batch = batch_limit.clamp(1, DEFAULT_IMAP_BATCH_LIMIT) as usize;
        while !rows.is_empty() {
            let take = rows.len().min(batch);
            consumer.consume(rows.drain(..take).collect()).await?;
        }
        Ok(status)
    }

    /// 一次文件夹同步拉取：`examine` 拿到状态后由 `consumer.begin` 决定拉取指令。
    ///
    /// 默认实现为「examine + 逐批 fetch」两阶段（fake/兼容后端可不建会话复用）；
    /// 生产 `AsyncImapClient` 覆盖为**单连接**完成 EXAMINE+拉取。
    async fn visit_folder_envelopes(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        batch_limit: u32,
        consumer: &mut dyn ImapEnvelopeBatchConsumer,
    ) -> AppResult<ImapMailboxStatus> {
        let status = self.examine(auth, mailbox).await?;
        match consumer.begin(&status).await? {
            ImapFetchDirective::Skip => {}
            ImapFetchDirective::UidTail { start_uid } => {
                let Some(uid_next) = status.uid_next else {
                    return Ok(status);
                };
                let final_uid = u32::try_from(uid_next.saturating_sub(1).min(u64::from(u32::MAX)))
                    .unwrap_or(u32::MAX);
                let mut next = start_uid;
                while next <= final_uid {
                    let end = next
                        .saturating_add(batch_limit.clamp(1, DEFAULT_IMAP_BATCH_LIMIT))
                        .saturating_sub(1)
                        .min(final_uid);
                    consumer
                        .consume(
                            self.fetch_uid_envelope_batch(auth, mailbox, next, end)
                                .await?,
                        )
                        .await?;
                    if end == u32::MAX {
                        break;
                    }
                    next = end.saturating_add(1);
                }
            }
            ImapFetchDirective::SinceDays {
                imap_date,
                max_uids,
            } => {
                let mut uids = self.uid_search_since(auth, mailbox, &imap_date).await?;
                uids.sort_unstable();
                uids.dedup();
                if let Some(max) = max_uids.filter(|max| *max > 0)
                    && uids.len() > max
                {
                    uids = uids.split_off(uids.len() - max);
                }
                let batch = batch_limit.clamp(1, DEFAULT_IMAP_BATCH_LIMIT) as usize;
                for uid_chunk in uids.chunks(batch) {
                    consumer
                        .consume(
                            self.fetch_uid_list_envelopes(auth, mailbox, uid_chunk)
                                .await?,
                        )
                        .await?;
                }
            }
        }
        Ok(status)
    }

    /// 一次文件夹例行周期：信封拉取后由 `consumer.reconcile_plan` 决定同会话 FLAGS 回拉。
    ///
    /// 默认实现走「`visit_folder_envelopes` + `reconcile_uid_list_flags`」两阶段，
    /// 保证 fake/兼容后端无需改动；生产 `AsyncImapClient` 覆盖为**单会话**完成。
    async fn visit_folder_cycle(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        batch_limit: u32,
        consumer: &mut dyn ImapEnvelopeBatchConsumer,
    ) -> AppResult<FolderCycleOutcome> {
        let status = self
            .visit_folder_envelopes(auth, mailbox, batch_limit, consumer)
            .await?;
        let (all_flags, changed_flags) = match consumer.reconcile_plan().await? {
            Some(plan) if !plan.uids.is_empty() => {
                self.reconcile_uid_list_flags(
                    auth,
                    mailbox,
                    &plan.uids,
                    plan.changed_since,
                    batch_limit,
                )
                .await?
            }
            _ => (Vec::new(), None),
        };
        Ok(FolderCycleOutcome {
            status,
            all_flags,
            changed_flags,
            verified_reconciliation: None,
        })
    }

    /// 对账用 flag 拉取：返回 `(全量 flags, CHANGEDSINCE 增量)`。
    ///
    /// 默认实现两次调用（fake/兼容后端）；生产实现合并为单会话。
    async fn reconcile_uid_list_flags(
        &self,
        auth: &ImapAuth<'_>,
        mailbox: &str,
        uids: &[u32],
        changed_since: Option<u64>,
        batch_limit: u32,
    ) -> AppResult<(Vec<ImapUidFlags>, Option<Vec<ImapUidFlags>>)> {
        let all = self.fetch_uid_list_flags(auth, mailbox, uids, None).await?;
        let changed = if let Some(modseq) = changed_since {
            Some(
                self.fetch_uid_list_flags(auth, mailbox, uids, Some(modseq))
                    .await?,
            )
        } else {
            None
        };
        let _ = batch_limit;
        Ok((all, changed))
    }
}
