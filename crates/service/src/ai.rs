//! AI 总结与撰写辅助的 应用命令与 DTO。
//!
//! 从 main.rs 拆出，降低单文件体量；命令经 crate root 重导出。

#[allow(clippy::wildcard_imports)]
use crate::*;
use mailbox_core::{AppConfig, AppPaths};
use mailbox_storage::AppSecretStore;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use uuid::Uuid;

pub(crate) static AI_JOBS: OnceLock<Mutex<HashMap<Uuid, AiJobRecord>>> = OnceLock::new();

// ai 子模块（helper 按子领域拆分，命令留在本文件）
pub mod deid;
pub(crate) mod importance_audit;
mod inbox;
pub mod jev;
mod jobs;
pub mod telemetry;
pub mod triage;

// 重导出子模块 helper，保持 `ai::*` 在 crate root 可达。
#[allow(unused_imports, clippy::wildcard_imports)]
pub(crate) use deid::*;
#[allow(unused_imports, clippy::wildcard_imports)]
pub(crate) use inbox::*;
#[allow(unused_imports, clippy::wildcard_imports)]
pub(crate) use jev::*;
#[allow(unused_imports, clippy::wildcard_imports)]
pub(crate) use jobs::*;
#[allow(unused_imports, clippy::wildcard_imports)]
pub(crate) use triage::*;

/// 读取模型配置。
///
/// # Errors
///
/// 解析配置、校验请求或执行所请求的配置操作失败时返回错误字符串。
pub fn llm_config_get() -> Result<LlmConfigStatusDto, String> {
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    let secrets = AppSecretStore;
    llm_config_status_from_config(&config, &secrets)
}

/// 设置模型配置。
///
/// # Errors
///
/// 解析配置、校验请求或执行所请求的配置操作失败时返回错误字符串。
pub async fn llm_config_set(request: LlmConfigSetRequestDto) -> Result<LlmConfigStatusDto, String> {
    require_app_unlocked()?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let mut config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    let secrets = AppSecretStore;
    update_llm_config(&mut config, &secrets, request, true)
        .await
        .map_err(|error| error.to_string())?;
    let config = AppConfig::update_at_paths(&paths, |stored| {
        stored.llm = config.llm.clone();
    })
    .map_err(|error| error.to_string())?;
    llm_config_status_from_config(&config, &secrets)
}

/// 测试模型配置。
///
/// # Errors
///
/// 解析配置、校验请求或执行所请求的配置操作失败时返回错误字符串。
pub async fn llm_config_test(request: LlmConfigSetRequestDto) -> Result<LlmConfigTestDto, String> {
    crate::network_policy::require_network_access_str()?;
    require_app_unlocked()?;
    let mut config = AppConfig::load_default().map_err(|error| error.to_string())?;
    let secrets = AppSecretStore;
    update_llm_config(&mut config, &secrets, request, false)
        .await
        .map_err(|error| error.to_string())
}

/// 生成摘要：邮件。
///
/// # Errors
///
/// 读取 AI 状态、验证输入或执行 AI 任务失败时返回错误字符串。
pub fn ai_summarize_message(
    request: AiSummarizeMessageRequestDto,
) -> Result<AiJobStartDto, String> {
    crate::network_policy::require_network_access_str()?;
    require_app_unlocked()?;
    let AiSummarizeMessageRequestDto { message_id } = request;
    let message_id = Uuid::parse_str(&message_id).map_err(|error| error.to_string())?;
    let job_id = Uuid::new_v4();
    let record = AiJobRecord {
        job_id,
        status: AiJobStatus::Queued,
        feature: "message_summary".to_owned(),
        message_id: Some(message_id),
        thread_id: None,
        result: None,
        error: None,
        truncated: false,
        progress: None,
        deid: None,
    };
    if let Some(existing) = register_ai_job(record)? {
        return Ok(existing);
    }
    // 并发位满时保持 Queued：run_message_summary_job 收尾会按 FIFO 派发。
    if running_summary_jobs() < MESSAGE_SUMMARY_PARALLEL {
        crate::platform::spawn(async move {
            run_message_summary_job(job_id, message_id).await;
        });
    } else {
        eprintln!("[ai] message_summary {job_id} queued (parallel slots full)");
    }
    Ok(AiJobStartDto {
        job_id: job_id.to_string(),
        status: AiJobStatus::Queued.as_str().to_owned(),
    })
}

/// 生成摘要：会话。
///
/// # Errors
///
/// 读取 AI 状态、验证输入或执行 AI 任务失败时返回错误字符串。
pub fn ai_summarize_thread(request: AiSummarizeThreadRequestDto) -> Result<AiJobStartDto, String> {
    crate::network_policy::require_network_access_str()?;
    require_app_unlocked()?;
    let AiSummarizeThreadRequestDto { thread_id } = request;
    let thread_id = Uuid::parse_str(&thread_id).map_err(|error| error.to_string())?;
    let job_id = Uuid::new_v4();
    let record = AiJobRecord {
        job_id,
        status: AiJobStatus::Queued,
        feature: "thread_summary".to_owned(),
        message_id: None,
        thread_id: Some(thread_id),
        result: None,
        error: None,
        truncated: false,
        progress: None,
        deid: None,
    };
    if let Some(existing) = register_ai_job(record)? {
        return Ok(existing);
    }
    crate::platform::spawn(async move {
        run_thread_summary_job(job_id, thread_id).await;
    });
    Ok(AiJobStartDto {
        job_id: job_id.to_string(),
        status: AiJobStatus::Queued.as_str().to_owned(),
    })
}

/// 读取草稿回复。
///
/// # Errors
///
/// 读取 AI 状态、验证输入或执行 AI 任务失败时返回错误字符串。
pub fn ai_draft_reply(request: AiDraftReplyRequestDto) -> Result<AiJobStartDto, String> {
    crate::network_policy::require_network_access_str()?;
    require_app_unlocked()?;
    validate_ai_draft_request(&request).map_err(|error| error.to_string())?;
    let message_id = request
        .message_id
        .as_deref()
        .map(Uuid::parse_str)
        .transpose()
        .map_err(|error| error.to_string())?;
    let job_id = Uuid::new_v4();
    let record = AiJobRecord {
        job_id,
        status: AiJobStatus::Queued,
        feature: "draft_reply".to_owned(),
        message_id,
        thread_id: None,
        result: None,
        error: None,
        truncated: false,
        progress: None,
        deid: None,
    };
    if let Some(existing) = register_ai_job(record)? {
        return Ok(existing);
    }
    crate::platform::spawn(async move {
        run_draft_reply_job(job_id, request).await;
    });
    Ok(AiJobStartDto {
        job_id: job_id.to_string(),
        status: AiJobStatus::Queued.as_str().to_owned(),
    })
}

/// 启动AI收件箱摘要。
///
/// # Errors
///
/// 读取 AI 状态、验证输入或执行 AI 任务失败时返回错误字符串。
#[allow(clippy::needless_pass_by_value, reason = "保持既有请求参数签名")]
pub fn ai_inbox_summary_start(
    request: AiInboxSummaryStartRequestDto,
) -> Result<AiJobStartDto, String> {
    crate::network_policy::require_network_access_str()?;
    require_app_unlocked()?;
    let now = now_epoch_secs();
    let week_start = request
        .week_start_epoch
        .unwrap_or_else(|| default_week_start_epoch(now));
    let since_24h = request
        .read_since_epoch
        .unwrap_or_else(|| now.saturating_sub(86_400));
    let utc_offset_secs = request
        .utc_offset_secs
        .unwrap_or_else(|| i64::from(chrono::Local::now().offset().local_minus_utc()));

    if !request.force
        && let Some(existing) = find_active_inbox_summary_job()
    {
        return Ok(AiJobStartDto {
            job_id: existing.to_string(),
            status: AiJobStatus::Running.as_str().to_owned(),
        });
    }

    let job_id = Uuid::new_v4();
    let record = AiJobRecord {
        job_id,
        status: AiJobStatus::Queued,
        feature: INBOX_SUMMARY_FEATURE.to_owned(),
        message_id: None,
        thread_id: None,
        result: None,
        error: None,
        truncated: false,
        progress: Some("queued".to_owned()),
        deid: None,
    };
    if let Some(existing) = register_ai_job(record)? {
        return Ok(existing);
    }
    crate::platform::spawn(async move {
        run_inbox_summary_job(job_id, week_start, since_24h, utc_offset_secs).await;
    });
    Ok(AiJobStartDto {
        job_id: job_id.to_string(),
        status: AiJobStatus::Queued.as_str().to_owned(),
    })
}

/// 读取收件箱摘要缓存。
///
/// # Errors
///
/// 读取 AI 状态、验证输入或执行 AI 任务失败时返回错误字符串。
pub fn ai_inbox_summary_cached() -> Result<Option<AiInboxSummaryCachedDto>, String> {
    require_app_unlocked()?;
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let active_job_id = find_active_inbox_summary_job().map(|id| id.to_string());
    let empty = || {
        active_job_id.clone().map(|id| AiInboxSummaryCachedDto {
            report: serde_json::Value::Null,
            is_fresh: false,
            is_generating: true,
            active_job_id: Some(id),
        })
    };
    let Some(mut report) = load_inbox_summary_cache(&paths)? else {
        return Ok(empty());
    };
    let store = open_mailbox_store_for_command(&paths)?;
    let config = AppConfig::load_from_paths(&paths).map_err(|error| error.to_string())?;
    let Some(scope) = &report.meta.cache_scope else {
        return Ok(empty());
    };
    if !summary_scope_is_current(scope, &config, &store)? {
        return Ok(empty());
    }
    let now = now_epoch_secs();
    let week_start = default_week_start_epoch(now);
    let since_24h = now.saturating_sub(86_400);
    let utc_offset_secs = i64::from(chrono::Local::now().offset().local_minus_utc());
    let is_fresh = report.meta.window_start_epoch == week_start
        && scope.read_since_epoch.abs_diff(since_24h) <= 15 * 60
        && scope.utc_offset_secs == utc_offset_secs
        && !store
            .inbox_has_delivery_after(scope.data_snapshot_epoch)
            .map_err(|error| error.to_string())?;
    // 计数与摘要保留同一生成时刻，避免把新窗口的邮件数显示在旧摘要上。
    report.meta.cache_scope = None;
    let report_value = serde_json::to_value(&report).map_err(|error| error.to_string())?;
    Ok(Some(AiInboxSummaryCachedDto {
        report: report_value,
        is_fresh,
        is_generating: active_job_id.is_some(),
        active_job_id,
    }))
}

/// 读取AI任务状态。
///
/// # Errors
///
/// 读取 AI 状态、验证输入或执行 AI 任务失败时返回错误字符串。
pub fn ai_job_status(request: AiJobRequestDto) -> Result<AiJobStatusDto, String> {
    require_app_unlocked()?;
    let AiJobRequestDto { job_id } = request;
    let job_id = Uuid::parse_str(&job_id).map_err(|error| error.to_string())?;
    let jobs = ai_jobs()
        .lock()
        .map_err(|_| "AI_JOB_STATE_POISONED".to_owned())?;
    let record = jobs
        .get(&job_id)
        .ok_or_else(|| format!("AI_JOB_NOT_FOUND: {job_id}"))?;
    Ok(AiJobStatusDto::from_record(record))
}

/// 取消指定的 AI 任务。
///
/// # Errors
///
/// 读取 AI 状态、验证输入或执行 AI 任务失败时返回错误字符串。
pub fn ai_cancel(request: AiJobRequestDto) -> Result<AiJobStatusDto, String> {
    require_app_unlocked()?;
    let AiJobRequestDto { job_id } = request;
    let job_id = Uuid::parse_str(&job_id).map_err(|error| error.to_string())?;
    let mut jobs = ai_jobs()
        .lock()
        .map_err(|_| "AI_JOB_STATE_POISONED".to_owned())?;
    let record = jobs
        .get_mut(&job_id)
        .ok_or_else(|| format!("AI_JOB_NOT_FOUND: {job_id}"))?;
    let changed = matches!(record.status, AiJobStatus::Queued | AiJobStatus::Running);
    if changed {
        record.status = AiJobStatus::Cancelled;
        record.error = Some("AI job cancelled by user".to_owned());
    }
    let status = AiJobStatusDto::from_record(record);
    drop(jobs);
    if changed {
        emit_ai_job_changed(job_id);
    }
    Ok(status)
}
