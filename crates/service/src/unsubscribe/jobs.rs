use super::*;
use crate::read_cancellation::ReadCancellation;

// ── 任务状态（前端轮询进度，避免「扫描中」假死） ─────────────────

/// 退订扫描任务状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnsubJobStatus {
    /// 入队。
    Queued,
    /// 运行中。
    Running,
    /// `succeeded`。
    Succeeded,
    /// 失败。
    Failed,
    /// 已取消。
    Cancelled,
}

#[derive(Debug, Clone)]
pub(crate) struct UnsubJobRecord {
    pub(crate) status: UnsubJobStatus,
    /// 阶段码：load | scan | exclude | extract | llm | assemble | done
    pub(crate) phase: String,
    /// 人类可读进度说明
    pub(crate) message: String,
    pub(crate) current: u32,
    pub(crate) total: u32,
    pub(crate) result: Option<UnsubscribeScanResultDto>,
    pub(crate) error: Option<String>,
    finished_epoch: Option<i64>,
    cancellation: ReadCancellation,
}

pub(crate) fn unsub_jobs() -> &'static Mutex<HashMap<Uuid, UnsubJobRecord>> {
    pub(crate) static JOBS: OnceLock<Mutex<HashMap<Uuid, UnsubJobRecord>>> = OnceLock::new();
    JOBS.get_or_init(|| Mutex::new(HashMap::new()))
}

impl UnsubJobRecord {
    pub(super) fn snapshot(&self, id: Uuid) -> UnsubscribeScanStatusDto {
        UnsubscribeScanStatusDto {
            job_id: id.to_string(),
            status: self.status,
            phase: self.phase.clone(),
            message: self.message.clone(),
            current: self.current,
            total: self.total,
            result: self.result.clone(),
            error: self.error.clone(),
        }
    }
}

pub(crate) fn latest_unsubscribe_snapshot() -> Result<Option<UnsubscribeScanStatusDto>, String> {
    let jobs = unsub_jobs()
        .lock()
        .map_err(|_| "UNSUB_JOB_STATE_POISONED")?;
    let cutoff = now_epoch().saturating_sub(60 * 60);
    Ok(jobs
        .iter()
        .filter(|(_, job)| job.finished_epoch.is_none_or(|finished| finished >= cutoff))
        .max_by_key(|(_, job)| job.finished_epoch.unwrap_or(i64::MAX))
        .map(|(&id, job)| job.snapshot(id)))
}

pub(crate) fn register_unsubscribe_job(join_active: bool) -> Result<(Uuid, bool), String> {
    let mut jobs = unsub_jobs()
        .lock()
        .map_err(|_| "UNSUB_JOB_STATE_POISONED")?;
    let cutoff = now_epoch().saturating_sub(60 * 60);
    jobs.retain(|_, job| job.finished_epoch.is_none_or(|finished| finished >= cutoff));
    if let Some((&id, job)) = jobs.iter().find(|(_, job)| job.finished_epoch.is_none()) {
        return if join_active && job.status != UnsubJobStatus::Cancelled {
            Ok((id, false))
        } else {
            Err("UNSUB_JOB_ALREADY_RUNNING".to_owned())
        };
    }
    while jobs.len() >= 8 {
        let Some(oldest) = jobs
            .iter()
            .min_by_key(|(_, job)| job.finished_epoch)
            .map(|(id, _)| *id)
        else {
            break;
        };
        jobs.remove(&oldest);
    }
    let id = Uuid::new_v4();
    jobs.insert(
        id,
        UnsubJobRecord {
            status: UnsubJobStatus::Queued,
            phase: "queued".to_owned(),
            message: "已排队…".to_owned(),
            current: 0,
            total: 0,
            result: None,
            error: None,
            finished_epoch: None,
            cancellation: ReadCancellation::default(),
        },
    );
    Ok((id, true))
}

pub(crate) fn cancel_unsubscribe_job(job_id: Uuid) -> Result<bool, String> {
    let mut jobs = unsub_jobs()
        .lock()
        .map_err(|_| "UNSUB_JOB_STATE_POISONED")?;
    let Some(job) = jobs.get_mut(&job_id) else {
        return Ok(false);
    };
    Ok(job.cancel())
}

impl UnsubJobRecord {
    fn cancel(&mut self) -> bool {
        if !matches!(
            self.status,
            UnsubJobStatus::Queued | UnsubJobStatus::Running
        ) {
            return false;
        }
        self.cancellation.cancel();
        self.status = UnsubJobStatus::Cancelled;
        "cancelled".clone_into(&mut self.phase);
        "已取消".clone_into(&mut self.message);
        true
    }
}

pub(crate) fn cancel_unsubscribe_on_lock() {
    if let Ok(mut jobs) = unsub_jobs().lock() {
        for job in jobs.values_mut() {
            job.cancel();
        }
    }
}

pub(crate) fn unsubscribe_cancellation(job_id: Uuid) -> Result<ReadCancellation, String> {
    unsub_jobs()
        .lock()
        .map_err(|_| "UNSUB_JOB_STATE_POISONED")?
        .get(&job_id)
        .map(|job| job.cancellation.clone())
        .ok_or_else(|| "UNSUB_JOB_NOT_FOUND".to_owned())
}

pub(crate) fn ensure_unsubscribe_running(job_id: Uuid) -> Result<(), String> {
    if crate::app_lock_blocks_background_work() {
        return Err("APP_LOCKED".to_owned());
    }
    let jobs = unsub_jobs()
        .lock()
        .map_err(|_| "UNSUB_JOB_STATE_POISONED")?;
    if jobs
        .get(&job_id)
        .is_some_and(|job| job.status == UnsubJobStatus::Cancelled)
    {
        return Err("UNSUB_JOB_CANCELLED".to_owned());
    }
    Ok(())
}

pub(crate) fn update_job_progress(
    job_id: Uuid,
    phase: &str,
    message: impl Into<String>,
    current: u32,
    total: u32,
) {
    let Ok(mut jobs) = unsub_jobs().lock() else {
        return;
    };
    let Some(rec) = jobs.get_mut(&job_id) else {
        return;
    };
    if !matches!(rec.status, UnsubJobStatus::Queued | UnsubJobStatus::Running) {
        return;
    }
    rec.status = UnsubJobStatus::Running;
    phase.clone_into(&mut rec.phase);
    rec.message = message.into();
    rec.current = current;
    rec.total = total;
}

pub(crate) fn complete_job(job_id: Uuid, result: UnsubscribeScanResultDto) {
    let Ok(mut jobs) = unsub_jobs().lock() else {
        return;
    };
    let Some(rec) = jobs.get_mut(&job_id) else {
        return;
    };
    rec.finished_epoch = Some(now_epoch());
    if rec.status == UnsubJobStatus::Cancelled {
        return;
    }
    rec.status = UnsubJobStatus::Succeeded;
    "done".clone_into(&mut rec.phase);
    rec.message = format!("完成：{} 条候选", result.items.len());
    rec.current = result.scanned;
    rec.total = result.scanned.max(1);
    rec.result = Some(result);
    rec.error = None;
}

pub(crate) fn fail_job(job_id: Uuid, error: String) {
    let Ok(mut jobs) = unsub_jobs().lock() else {
        return;
    };
    let Some(rec) = jobs.get_mut(&job_id) else {
        return;
    };
    rec.finished_epoch = Some(now_epoch());
    if rec.status == UnsubJobStatus::Cancelled {
        return;
    }
    rec.status = UnsubJobStatus::Failed;
    "failed".clone_into(&mut rec.phase);
    rec.message.clone_from(&error);
    rec.error = Some(error);
}

// ── 文本工具 ─────────────────────────────────────────────────────

pub(crate) fn now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}
