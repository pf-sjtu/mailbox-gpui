use super::*;

/// `DbService` 路径的逐批 `SQLite` 提交器 + 会话内拉取计划决策者。
///
/// `begin` 在会话 `EXAMINE` 后执行：UIDVALIDITY 校验/重置 purge、首次/回溯/大空洞
/// 分支决策，并返回 `ImapFetchDirective` 指挥 source 在同一条连接上拉取。
/// 每次 `consume` 只排入一个短事务；网络会话和 `SQLite` 连接从不同时被持有。
#[allow(
    clippy::struct_excessive_bools,
    reason = "分支决策标志语义相互正交，合并为枚举反而会混淆 begin/consume 的状态分工"
)]
pub(crate) struct ServiceEnvelopeBatchConsumer {
    pub(crate) db: DbService,
    pub(crate) account_id: AccountId,
    pub(crate) folder_id: mailbox_core::FolderId,
    /// 会话开始前的本地游标快照（分支决策与 expected 乐观锁基线）。
    pub(crate) local_state: Option<ImapFolderState>,
    pub(crate) history_backfill: bool,
    pub(crate) lookback: Option<u32>,
    pub(crate) delivery_baseline_ready: bool,
    pub(crate) cancelled: Option<fn() -> bool>,
    /// 本夹是否参与 flags 对账（Junk/Trash 由调用方置 false）。
    pub(crate) reconcile_enabled: bool,
    /// `reconcile_plan` 是否已返回 `Some`（调用方据此决定是否落地对账结果）。
    pub(crate) reconcile_planned: bool,
    // ---- 以下由 begin() 依据远端 status 填充 ----
    pub(crate) uid_validity: u64,
    pub(crate) highest_modseq: Option<u64>,
    pub(crate) remote_uid_next: u64,
    pub(crate) uidvalidity_reset: bool,
    /// UIDVALIDITY 重置时 purge 出的孤儿 blob refs；会话结束后由调用方删文件。
    pub(crate) orphan_blob_refs: Vec<String>,
    /// begin 选择了 `UidTail`/`Skip`：终态 `uid_next` 直接写远端值，不用 `max_fetched` 推导。
    pub(crate) tail_or_skip: bool,
    pub(crate) advance_forward_cursor: bool,
    pub(crate) is_new_delivery: bool,
    pub(crate) expected_cursor: Option<ImapFolderState>,
    pub(crate) inserted: usize,
    pub(crate) skipped_existing: usize,
    pub(crate) max_fetched_uid: Option<u32>,
}

impl ServiceEnvelopeBatchConsumer {
    pub(crate) fn check_cancelled(&self) -> AppResult<()> {
        if self.cancelled.is_some_and(|cancelled| cancelled()) {
            return Err(AppError::validation(
                "APP_LOCKED",
                "sync cancelled because the app is locked",
            ));
        }
        Ok(())
    }

    /// 本地信封可逐批提交；只有对账事务可以推进已确认的 MODSEQ。
    pub(crate) fn preserve_reconcile_checkpoint(&self, state: &mut ImapFolderState) {
        if self.reconcile_enabled {
            let baseline = self
                .local_state
                .as_ref()
                .filter(|local| !self.uidvalidity_reset && local.uid_validity == state.uid_validity)
                .and_then(reconciled_modseq);
            set_reconciled_modseq(state, baseline);
        }
    }
}

#[async_trait]
impl ImapEnvelopeBatchConsumer for ServiceEnvelopeBatchConsumer {
    async fn begin(&mut self, status: &ImapMailboxStatus) -> AppResult<ImapFetchDirective> {
        self.check_cancelled()?;
        self.uid_validity = required_uid_validity(status)?;
        self.remote_uid_next = required_uid_next(status)?;
        self.highest_modseq = status.highest_modseq;
        self.uidvalidity_reset = uidvalidity_changed(self.local_state.as_ref(), self.uid_validity);
        if self.reconcile_enabled
            && !self.uidvalidity_reset
            && self
                .local_state
                .as_ref()
                .and_then(|state| state.uid_next)
                .is_some_and(|local| local > self.remote_uid_next)
        {
            return Err(AppError::validation(
                "IMAP_UIDNEXT_REGRESSED",
                "同一 UIDVALIDITY 下服务器 UIDNEXT 回退",
            ));
        }
        if self.uidvalidity_reset {
            let account_id = self.account_id;
            let folder_id = self.folder_id;
            let (_count, orphans) = self
                .db
                .write(move |store| {
                    store.purge_imap_folder_messages_collect_orphaned_blobs(account_id, folder_id)
                })
                .await?;
            self.orphan_blob_refs = orphans;
        }
        let start_uid = sync_start_uid(self.local_state.as_ref(), self.uidvalidity_reset);
        let is_first_pass = self.local_state.is_none() || self.uidvalidity_reset;
        let large_catch_up = !self.history_backfill
            && self.lookback.is_some()
            && self.remote_uid_next.saturating_sub(start_uid) > 2_000;
        self.expected_cursor.clone_from(&self.local_state);
        if (is_first_pass || self.history_backfill || large_catch_up) && self.lookback.is_some() {
            self.advance_forward_cursor = is_first_pass || large_catch_up || !self.history_backfill;
            self.is_new_delivery = self.delivery_baseline_ready
                && !is_first_pass
                && !self.history_backfill
                && !self.uidvalidity_reset;
            Ok(ImapFetchDirective::SinceDays {
                imap_date: imap_since_date_days_ago(self.lookback.unwrap_or(30)),
                max_uids: search_since_max_uids(
                    self.history_backfill,
                    is_first_pass,
                    large_catch_up,
                ),
            })
        } else if start_uid >= self.remote_uid_next {
            self.tail_or_skip = true;
            Ok(ImapFetchDirective::Skip)
        } else {
            self.tail_or_skip = true;
            self.advance_forward_cursor = true;
            self.is_new_delivery = self.delivery_baseline_ready
                && self
                    .local_state
                    .as_ref()
                    .and_then(|state| state.uid_next)
                    .is_some()
                && !self.history_backfill
                && !self.uidvalidity_reset;
            Ok(ImapFetchDirective::UidTail {
                start_uid: u32_from_u64(start_uid)?,
            })
        }
    }

    async fn retain_missing_history_uids(&mut self, uids: &mut Vec<u32>) -> AppResult<()> {
        self.check_cancelled()?;
        let (account, folder, validity) = (self.account_id, self.folder_id, self.uid_validity);
        let candidates = uids.clone();
        let existing = self
            .db
            .read(move |store| store.imap_existing_uids(account, folder, validity, &candidates))
            .await?;
        self.skipped_existing += existing.len();
        uids.retain(|uid| !existing.contains(uid));
        Ok(())
    }

    async fn consume(&mut self, envelopes: Vec<ImapEnvelope>) -> AppResult<()> {
        self.check_cancelled()?;
        if envelopes.is_empty() {
            return Ok(());
        }
        let batch_max_uid = envelopes.iter().map(|envelope| envelope.uid).max();
        let last_uid = batch_max_uid.map_or(0, u64::from);
        let next_cursor = if self.advance_forward_cursor {
            last_uid.saturating_add(1).min(self.remote_uid_next)
        } else {
            // 历史时间窗可能排除中间 UID，不能替代正常向前扫描的游标。
            self.expected_cursor
                .as_ref()
                .and_then(|state| state.uid_next)
                .unwrap_or(self.remote_uid_next)
        };
        let mut state = folder_state(
            self.folder_id,
            self.uid_validity,
            next_cursor,
            self.highest_modseq,
            last_uid,
        );
        self.preserve_reconcile_checkpoint(&mut state);
        let account_id = self.account_id;
        let folder_id = self.folder_id;
        let uid_validity = self.uid_validity;
        let expected = self.expected_cursor.clone();
        let is_new_delivery = self.is_new_delivery;
        let committed_state = state.clone();
        let (inserted, skipped) = self
            .db
            .write(move |store| {
                // 批内一次集合查重，替代逐条 message_id_by_imap_uid（N+1）。
                let batch_uids = envelopes
                    .iter()
                    .map(|envelope| envelope.uid)
                    .collect::<Vec<_>>();
                let existing =
                    store.imap_existing_uids(account_id, folder_id, uid_validity, &batch_uids)?;
                let mut rows = Vec::new();
                let mut skipped = 0;
                for envelope in envelopes {
                    if existing.contains(&envelope.uid) {
                        skipped += 1;
                        continue;
                    }
                    rows.push(envelope_ingest(
                        account_id,
                        folder_id,
                        uid_validity,
                        &envelope,
                    ));
                }
                let inserted = rows.len();
                store.commit_sized_imap_envelope_batch(
                    account_id,
                    &committed_state,
                    &rows,
                    is_new_delivery,
                    expected.as_ref(),
                )?;
                Ok((inserted, skipped))
            })
            .await?;
        self.inserted += inserted;
        self.skipped_existing += skipped;
        self.max_fetched_uid = self.max_fetched_uid.max(batch_max_uid);
        self.expected_cursor = Some(state);
        Ok(())
    }

    /// 信封拉取完成后给出同会话 FLAGS 对账计划（本地 UID + `CHANGEDSINCE`）。
    ///
    /// 读取点与旧「同步后对账」语义一致：映射在信封批已提交后查询，
    /// `CHANGEDSINCE` 基线仍取会话开始前的本地游标快照。
    async fn reconcile_plan(&mut self) -> AppResult<Option<ReconcileFlagsPlan>> {
        self.check_cancelled()?;
        if !self.reconcile_enabled || self.uidvalidity_reset {
            return Ok(None);
        }
        self.reconcile_planned = true;
        let account_id = self.account_id;
        let folder_id = self.folder_id;
        let uid_validity = self.uid_validity;
        let uids = self
            .db
            .read(move |store| store.imap_reconcile_uids(account_id, folder_id, uid_validity))
            .await?;
        let changed_since = condstore_changed_since(self.local_state.as_ref(), self.highest_modseq);
        Ok(Some(ReconcileFlagsPlan {
            uids,
            changed_since,
        }))
    }

    fn verified_reconcile_plan(&mut self) -> AppResult<Option<VerifiedReconcilePlan>> {
        self.check_cancelled()?;
        if !self.reconcile_enabled || self.uidvalidity_reset {
            return Ok(None);
        }
        self.reconcile_planned = true;
        let since = self
            .local_state
            .as_ref()
            .filter(|local| local.uid_validity == Some(self.uid_validity))
            .and_then(reconciled_modseq);
        Ok(Some(VerifiedReconcilePlan { since }))
    }
}
