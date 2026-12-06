use super::*;
use sha2::{Digest as _, Sha256};
use std::sync::{Mutex, PoisonError};

type BatchKey = [u8; 32];
type BatchOutputs = Vec<Option<LlmSummaryPayload>>;

struct FailedBatches {
    job_id: Uuid,
    key: BatchKey,
    outputs: BatchOutputs,
}

struct RetrySlot {
    revision: u64,
    owner: Option<Uuid>,
    failed: Option<FailedBatches>,
}

impl RetrySlot {
    const fn new() -> Self {
        Self {
            revision: 0,
            owner: None,
            failed: None,
        }
    }

    fn invalidate(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.owner = None;
        self.failed = None;
    }

    fn claim(&mut self, context: RetryContext) -> Result<Option<FailedBatches>, String> {
        if self.revision != context.revision {
            return Err("AI_JOB_CONTEXT_EXPIRED".into());
        }
        self.owner = Some(context.job_id);
        Ok(self.failed.take())
    }

    fn save_failure(&mut self, context: RetryContext, key: BatchKey, outputs: BatchOutputs) {
        if self.revision == context.revision
            && self.owner == Some(context.job_id)
            && outputs.iter().any(Option::is_some)
        {
            self.failed = Some(FailedBatches {
                job_id: context.job_id,
                key,
                outputs,
            });
        }
    }
}

// 只保留上一轮失败的未还原批结果。内存随进程退出或应用锁定清空。
static INBOX_RETRY: Mutex<RetrySlot> = Mutex::new(RetrySlot::new());

pub(crate) fn clear_inbox_summary_retry() {
    INBOX_RETRY
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .invalidate();
}

#[derive(Clone, Copy)]
pub(super) struct RetryContext {
    pub(super) job_id: Uuid,
    revision: u64,
}

impl RetryContext {
    pub(super) fn start(job_id: Uuid) -> Result<Self, String> {
        let revision = INBOX_RETRY
            .lock()
            .map_err(|_| "AI_JOB_STATE_POISONED")?
            .revision;
        let context = Self { job_id, revision };
        context.ensure_live()?;
        Ok(context)
    }

    pub(super) fn ensure_live(self) -> Result<(), String> {
        crate::require_app_unlocked()?;
        self.ensure_current()
    }

    pub(super) fn ensure_current(self) -> Result<(), String> {
        if is_ai_job_cancelled(self.job_id) {
            return Err("AI job cancelled".to_owned());
        }
        if INBOX_RETRY
            .lock()
            .map_err(|_| "AI_JOB_STATE_POISONED")?
            .revision
            != self.revision
        {
            return Err("AI_JOB_CONTEXT_EXPIRED".into());
        }
        Ok(())
    }

    pub(super) fn take_outputs(self, key: BatchKey, count: usize) -> Result<BatchOutputs, String> {
        let previous = self.claim_pending()?;
        Ok(reusable_outputs(previous, key, count, is_ai_job_cancelled)
            .unwrap_or_else(|| (0..count).map(|_| None).collect()))
    }

    pub(super) fn discard_pending(self) -> Result<(), String> {
        self.claim_pending()?;
        Ok(())
    }

    fn claim_pending(self) -> Result<Option<FailedBatches>, String> {
        let mut slot = INBOX_RETRY.lock().map_err(|_| "AI_JOB_STATE_POISONED")?;
        // 锁内复核，避免已取消的旧 runner 在新任务领取之后重新取得写入权。
        if is_ai_job_cancelled(self.job_id) {
            return Err("AI job cancelled".to_owned());
        }
        slot.claim(self)
    }

    pub(super) fn save_failure(self, key: BatchKey, outputs: BatchOutputs) {
        if self.ensure_live().is_ok()
            && let Ok(mut slot) = INBOX_RETRY.lock()
            && !is_ai_job_cancelled(self.job_id)
        {
            slot.save_failure(self, key, outputs);
        }
    }
}

fn reusable_outputs(
    previous: Option<FailedBatches>,
    key: BatchKey,
    count: usize,
    cancelled: impl FnOnce(Uuid) -> bool,
) -> Option<BatchOutputs> {
    let previous = previous?;
    (previous.key == key && previous.outputs.len() == count && !cancelled(previous.job_id))
        .then_some(previous.outputs)
}

/// 以实际发出的有序请求和邮件身份为准，滚动时间边界未改变样本时仍可续跑。
/// 脱敏映射参与比较，但缓存只保留摘要哈希与未还原批结果。
pub(super) fn batch_retry_key(
    scope: &InboxSummaryScope,
    config: &AppConfig,
    batches: &[Vec<&PreparedMessage>],
    requests: &[LlmChatRequest],
    tool: &LlmToolDefinition,
    deid: &DeidSession,
    api_key: Option<&str>,
) -> Result<BatchKey, String> {
    let message_ids: Vec<_> = batches
        .iter()
        .flatten()
        .map(|message| {
            let envelope = &message.envelope;
            (envelope.id, envelope.account_id, envelope.folder_id)
        })
        .collect();
    let mut originals: Vec<_> = deid.originals.iter().collect();
    originals.sort_unstable_by(|a, b| a.0.cmp(b.0));
    let credential_hash = api_key.map(|key| <[u8; 32]>::from(Sha256::digest(key.as_bytes())));
    // 档案命中时没有 health 的单独模型版本。已有策略版本包含检测模型版本。
    let fallback_model = deid
        .policy_version
        .is_empty()
        .then_some(&deid.model_version);
    let serialized = serde_json::to_vec(&(
        &scope.account_ids,
        &scope.configuration_sha256,
        config.app_lock.enabled,
        config.database_encryption.enabled,
        message_ids,
        requests,
        tool,
        deid.enabled(),
        &deid.policy_version,
        fallback_model,
        originals,
        credential_hash,
    ))
    .map_err(|error| error.to_string())?;
    Ok(Sha256::digest(serialized).into())
}

#[cfg(test)]
mod tests;
