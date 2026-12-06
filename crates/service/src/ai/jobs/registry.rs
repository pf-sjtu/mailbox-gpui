use super::*;

/// 仅广播 ID。读取结果仍须经过应用锁检查。
pub(crate) fn emit_ai_job_changed(job_id: Uuid) {
    if let Some(supervisor) = crate::runtime::SUPERVISOR.get() {
        supervisor
            .app
            .emit(crate::platform::AppEvent::AiJobChanged(job_id));
    }
}

/// 获取/初始化全局 AI 任务注册表（所有模块通过 `use super::*` 共享）。
pub(crate) fn ai_jobs() -> &'static Mutex<HashMap<Uuid, AiJobRecord>> {
    AI_JOBS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 注册顺序队列（FIFO 派发依据）。
fn job_order() -> &'static Mutex<std::collections::VecDeque<Uuid>> {
    pub(crate) static ORDER: OnceLock<Mutex<std::collections::VecDeque<Uuid>>> = OnceLock::new();
    ORDER.get_or_init(|| Mutex::new(std::collections::VecDeque::new()))
}

/// 手动 `message_summary` 任务的最大并行数：超出部分保持 `Queued`，
/// 由 [`dispatch_pending_summary_jobs`] 在运行位空出时按 FIFO 补位。
pub(crate) const MESSAGE_SUMMARY_PARALLEL: usize = 2;

/// 当前 `message_summary` 运行中的任务数。
pub(crate) fn running_summary_jobs() -> usize {
    let Ok(jobs) = ai_jobs().lock() else {
        return MESSAGE_SUMMARY_PARALLEL;
    };
    jobs.values()
        .filter(|r| r.feature == "message_summary" && r.status == AiJobStatus::Running)
        .count()
}

/// 运行位空出时派发最早的 queued `message_summary` 任务（FIFO）。
/// 在 `run_message_summary_job` 收尾处调用；新任务由 runner 自行置 Running。
pub(crate) fn dispatch_pending_summary_jobs() {
    let next = {
        let Ok(mut jobs) = ai_jobs().lock() else {
            return;
        };
        let running = jobs
            .values()
            .filter(|r| r.feature == "message_summary" && r.status == AiJobStatus::Running)
            .count();
        if running >= MESSAGE_SUMMARY_PARALLEL {
            return;
        }
        let Ok(order) = job_order().lock() else {
            return;
        };
        // 同一锁内把胜出者置 Running：防止下一次派发在 runner 异步
        // 置位之前重复选中同一 queued 任务。
        order
            .iter()
            .find(|id| {
                jobs.get(id).is_some_and(|r| {
                    r.feature == "message_summary" && r.status == AiJobStatus::Queued
                })
            })
            .and_then(|id| {
                jobs.get_mut(id).map(|r| {
                    r.status = AiJobStatus::Running;
                    (r.job_id, r.message_id)
                })
            })
    };
    let Some((job_id, Some(message_id))) = next else {
        return;
    };
    crate::platform::spawn(async move {
        run_message_summary_job(job_id, message_id).await;
    });
}

pub(crate) async fn acquire_body_work() -> Result<tokio::sync::OwnedSemaphorePermit, String> {
    pub(crate) static WORK: OnceLock<std::sync::Arc<tokio::sync::Semaphore>> = OnceLock::new();
    WORK.get_or_init(|| std::sync::Arc::new(tokio::sync::Semaphore::new(2)))
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| "BODY_WORK_QUEUE_CLOSED".into())
}

pub(crate) fn register_ai_job(record: AiJobRecord) -> Result<Option<AiJobStartDto>, String> {
    let mut jobs = ai_jobs().lock().map_err(|_| "AI_JOB_STATE_POISONED")?;
    let active = |r: &&AiJobRecord| matches!(r.status, AiJobStatus::Queued | AiJobStatus::Running);
    if record.feature != "draft_reply"
        && let Some(existing) = jobs.values().filter(active).find(|r| {
            r.feature == record.feature
                && r.message_id == record.message_id
                && r.thread_id == record.thread_id
        })
    {
        return Ok(Some(AiJobStartDto {
            job_id: existing.job_id.to_string(),
            status: existing.status.as_str().into(),
        }));
    }
    if jobs.values().filter(active).count() >= 8 {
        return Err("AI_QUEUE_FULL: 已有过多任务，请稍后重试".into());
    }
    let mut order = job_order().lock().map_err(|_| "AI_JOB_STATE_POISONED")?;
    while jobs.values().filter(|r| !active(r)).count() > 100 {
        let Some(index) = order.iter().position(|id| {
            jobs.get(id)
                .is_none_or(|r| !matches!(r.status, AiJobStatus::Queued | AiJobStatus::Running))
        }) else {
            break;
        };
        if let Some(id) = order.remove(index) {
            jobs.remove(&id);
        }
    }
    order.push_back(record.job_id);
    jobs.insert(record.job_id, record);
    Ok(None)
}

/// 任务进入 Running：同时写入脱敏徽标（`applied`/`off`，`None` 表示配置不可读）。
pub(crate) fn set_ai_job_running(job_id: Uuid, deid: Option<String>) -> bool {
    let Ok(mut jobs) = ai_jobs().lock() else {
        return false;
    };
    let Some(record) = jobs.get_mut(&job_id) else {
        return false;
    };
    if record.status == AiJobStatus::Cancelled {
        return false;
    }
    record.status = AiJobStatus::Running;
    record.deid = deid;
    drop(jobs);
    emit_ai_job_changed(job_id);
    true
}

pub(crate) fn complete_ai_job(job_id: Uuid, summary: String, truncated: bool) {
    let Ok(mut jobs) = ai_jobs().lock() else {
        return;
    };
    let Some(record) = jobs.get_mut(&job_id) else {
        return;
    };
    if record.status == AiJobStatus::Cancelled {
        return;
    }
    record.status = AiJobStatus::Succeeded;
    record.result = Some(summary);
    record.error = None;
    record.truncated = truncated;
    drop(jobs);
    emit_ai_job_changed(job_id);
}

pub(crate) fn fail_ai_job(job_id: Uuid, error: String) {
    let Ok(mut jobs) = ai_jobs().lock() else {
        return;
    };
    let Some(record) = jobs.get_mut(&job_id) else {
        return;
    };
    if record.status == AiJobStatus::Cancelled {
        return;
    }
    record.status = AiJobStatus::Failed;
    record.error = Some(error);
    drop(jobs);
    emit_ai_job_changed(job_id);
}
