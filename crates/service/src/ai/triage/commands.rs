//! 应用配置、状态查询和手动执行接口。

use super::*;

/// 读取 AI 自动分级流水线配置。
///
/// # Errors
///
/// 读取 AI 状态、验证输入或执行 AI 任务失败时返回错误字符串。
pub fn ai_triage_config_get() -> Result<AiTriageConfigDto, String> {
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    Ok(AiTriageConfigDto::from_config(&config.ai_triage))
}

/// 保存流水线配置（数值域收敛后写盘），并戳醒 worker 立即生效。
///
/// # Errors
///
/// 读取 AI 状态、验证输入或执行 AI 任务失败时返回错误字符串。
#[allow(clippy::needless_pass_by_value, reason = "保持既有请求参数签名")]
pub fn ai_triage_config_set(request: AiTriageConfigDto) -> Result<AiTriageConfigDto, String> {
    require_app_unlocked()?;
    let next = request.clamped().into_config();
    let paths = AppPaths::default_paths().map_err(|error| error.to_string())?;
    let config = AppConfig::update_at_paths(&paths, move |stored| {
        stored.ai_triage = next;
    })
    .map_err(|error| error.to_string())?;
    TRIAGE_WAKE.notify_one();
    Ok(AiTriageConfigDto::from_config(&config.ai_triage))
}

/// 流水线运行状态与待办计数。
///
/// # Errors
///
/// 读取 AI 状态、验证输入或执行 AI 任务失败时返回错误字符串。
pub async fn ai_triage_status() -> Result<AiTriageStatusDto, String> {
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    current_triage_status(&config)
        .await
        .ok_or_else(|| "AI_TRIAGE_STATUS_UNAVAILABLE".to_owned())
}

/// 状态 DTO 计算（命令与 worker 轮末事件共用）；DB 不可用时返回 None。
pub(crate) async fn current_triage_status(config: &AppConfig) -> Option<AiTriageStatusDto> {
    let db = crate::database::service().ok()?;
    let now = now_epoch_secs();
    let cutoff = now.saturating_sub(i64::from(config.ai_triage.scope_days) * 86_400);
    let retry_before = now.saturating_sub(TRIAGE_RETRY_COOLDOWN_SECS);
    let transient_before = now.saturating_sub(TRIAGE_TRANSIENT_COOLDOWN_SECS);
    let (pending_bodies, pending_summaries, failed) = db
        .read(move |store| {
            store.count_ai_pending(cutoff, retry_before, transient_before, TRIAGE_MAX_ATTEMPTS)
        })
        .await
        .ok()?;
    Some(AiTriageStatusDto {
        running: triage_is_running(),
        pending_bodies,
        pending_summaries,
        failed,
        last_round_epoch: triage_last_round_epoch(),
    })
}

/// 手动戳醒流水线（worker 锁门/开关检查仍生效）。
///
/// 先把仍有重试预算的 `failed` 记录冷却清零再唤醒——否则冷却期内的
/// 失败邮件即使点了「立即运行」也不会被重试，按钮形同虚设。
///
/// # Errors
///
/// 读取 AI 状态、验证输入或执行 AI 任务失败时返回错误字符串。
pub async fn ai_triage_run_now() -> Result<(), String> {
    crate::network_policy::require_network_access_str()?;
    require_app_unlocked()?;
    let db = crate::database::service().map_err(|error| error.to_string())?;
    let reset = db
        .write(move |store| store.reset_ai_retry_cooldowns(TRIAGE_MAX_ATTEMPTS))
        .await
        .unwrap_or(0);
    if reset > 0 {
        eprintln!("[triage] run_now: reset cooldown on {reset} failed records");
    }
    TRIAGE_WAKE.notify_one();
    Ok(())
}

/// 单封邮件的 AI 总结与重要度。
///
/// 邮件存在即返回 DTO：无 `message_ai_summaries` 记录时 `status="none"`
///（`in_scope` 仍现算，供阅读器区分「等待自动总结」与「范围外可手动」）；
/// 邮件不存在返回 `None`。
///
/// # Errors
///
/// 读取 AI 状态、验证输入或执行 AI 任务失败时返回错误字符串。
pub async fn ai_message_summary_get(
    request: AiMessageSummaryRequestDto,
) -> Result<Option<MessageAiSummaryDto>, String> {
    let message_id = Uuid::parse_str(&request.message_id).map_err(|error| error.to_string())?;
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    let db = crate::database::service().map_err(|error| error.to_string())?;
    message_summary_dto(db, message_id, &config).await
}

/// 清理候选：有效重要度 <= threshold（缺省用配置 `cleanup_threshold`）。
///
/// # Errors
///
/// 读取 AI 状态、验证输入或执行 AI 任务失败时返回错误字符串。
pub async fn ai_cleanup_candidates(
    request: AiCleanupCandidatesRequestDto,
) -> Result<Vec<AiCleanupCandidateDto>, String> {
    require_app_unlocked()?;
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    let threshold = request
        .threshold
        .unwrap_or(config.ai_triage.cleanup_threshold)
        .min(5);
    let limit = request.limit.unwrap_or(200);
    let db = crate::database::service().map_err(|error| error.to_string())?;
    db.read(move |store| {
        let candidates = store.list_ai_cleanup_candidates(threshold, limit)?;
        Ok(candidates
            .into_iter()
            .map(|candidate| {
                let mut message = MessageEnvelopeDto::from_envelope(candidate.envelope);
                message.importance = Some(candidate.importance);
                AiCleanupCandidateDto {
                    message,
                    importance: candidate.importance,
                    summary: candidate.summary,
                }
            })
            .collect())
    })
    .await
    .map_err(|error| error.to_string())
}

/// 清理流程中「保留」：有效重要度 +`keep_bonus` 并标记 reviewed。
///
/// # Errors
///
/// 读取 AI 状态、验证输入或执行 AI 任务失败时返回错误字符串。
pub async fn ai_message_keep(
    request: AiMessageSummaryRequestDto,
) -> Result<MessageAiSummaryDto, String> {
    adjust_importance_command(request.message_id, true).await
}

/// 撤销最近一次「保留」：回退 `keep_bonus` 并清除 reviewed，
/// 使该邮件重新成为清理候选。
///
/// # Errors
///
/// 读取 AI 状态、验证输入或执行 AI 任务失败时返回错误字符串。
pub async fn ai_message_unkeep(
    request: AiMessageSummaryRequestDto,
) -> Result<MessageAiSummaryDto, String> {
    adjust_importance_command(request.message_id, false).await
}

/// keep/unkeep 共用：按 `keep` 决定加减 `keep_bonus` 与 reviewed 标记，然后回读并发事件。
async fn adjust_importance_command(
    message_id: String,
    keep: bool,
) -> Result<MessageAiSummaryDto, String> {
    require_app_unlocked()?;
    let message_id = Uuid::parse_str(&message_id).map_err(|error| error.to_string())?;
    let config = AppConfig::load_default().map_err(|error| error.to_string())?;
    let bonus = i32::from(config.ai_triage.keep_bonus);
    let delta = if keep { bonus } else { -bonus };
    let db = crate::database::service().map_err(|error| error.to_string())?;
    db.write(move |store| store.adjust_message_importance(message_id, delta, keep))
        .await
        .map_err(|error| error.to_string())?;
    let dto = message_summary_dto(db, message_id, &config)
        .await?
        .ok_or_else(|| format!("AI_SUMMARY_NOT_FOUND: {message_id}"))?;
    emit_ai_message_summary(&dto);
    Ok(dto)
}
