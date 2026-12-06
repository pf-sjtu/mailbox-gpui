use super::*;
use std::sync::Arc;
use tokio::sync::Semaphore;

/// 单轮最多总结的候选数。
const SUMMARY_CANDIDATE_LIMIT: u32 = 100;

/// 单条候选的外发边界判定结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SummaryItemOutcome {
    Done,
    Failed,
    /// 开关在外发前被关闭：不请求 LLM、不计 attempts，下轮重开后续跑。
    Paused,
}

/// 自动总结的外发边界门：每封候选在实际 LLM 调用前重读最新配置。
///
/// 只做自动通道的开关校验；手动 `ai_message_summary_start` 不经此门，
/// 保证「自动关、手动仍可用」。
fn auto_summary_gate_open() -> bool {
    AppConfig::load_default().is_ok_and(|latest| summary_auto_enabled(&latest))
}

/// 自动总结生效条件（纯函数，便于测试）：自动开关 + LLM 启用。
fn summary_auto_enabled(config: &AppConfig) -> bool {
    config.ai_triage.auto_summary_enabled && config.llm.enabled
}

/// 单条候选执行：先过最新开关门，再进入 LLM 总结持久化。
async fn summarize_candidate(message_id: Uuid, gate: fn() -> bool) -> SummaryItemOutcome {
    if !gate() || crate::app_lock_blocks_background_work() {
        return SummaryItemOutcome::Paused;
    }
    match summarize_and_persist(message_id, crate::ai::telemetry::Pipeline::Triage).await {
        Ok(Some(dto)) => {
            if let Some(bucket) = infer_l2_bucket_from_summary(&dto)
                && let Ok(db) = crate::database::service()
            {
                let _ = db
                    .write(move |store| {
                        store
                            .merge_message_classification(
                                message_id,
                                bucket,
                                None,
                                None,
                                mailbox_core::CategorySource::L2Llm,
                                false,
                            )
                            .map(|_| ())
                    })
                    .await;
            }
            SummaryItemOutcome::Done
        }
        Ok(None) => SummaryItemOutcome::Paused,
        Err(_) => SummaryItemOutcome::Failed,
    }
}

fn infer_l2_bucket_from_summary(
    dto: &crate::MessageAiSummaryDto,
) -> Option<mailbox_core::CategoryBucket> {
    let imp = dto.importance?;
    let summary_lower = dto.summary.to_ascii_lowercase();
    if imp >= 4 {
        Some(mailbox_core::CategoryBucket::Priority)
    } else if summary_lower.contains("action required")
        || summary_lower.contains("待办")
        || summary_lower.contains("审批")
        || summary_lower.contains("请确认")
    {
        Some(mailbox_core::CategoryBucket::Action)
    } else if imp <= 1
        && (summary_lower.contains("newsletter")
            || summary_lower.contains("营销")
            || summary_lower.contains("推广")
            || summary_lower.contains("订阅"))
    {
        Some(mailbox_core::CategoryBucket::Newsletter)
    } else {
        None
    }
}

/// 总结阶段：返回 `(成功数, 失败数, 暂停数)`。
///
/// 仅当 `auto_summary_enabled` 且 `llm.enabled` 时执行；候选为 Inbox 内
/// 正文已下载、无记录或 `failed` 且过了冷却期的邮件。并发队列中每条在
/// 外发边界重读最新开关，被暂停的条目不产生任何 LLM 请求与 attempts 计数。
pub(crate) async fn run_summary_stage(
    triage: &mailbox_core::AiTriageConfig,
    config: &AppConfig,
) -> (usize, usize, usize) {
    if !triage.auto_summary_enabled || !config.llm.enabled {
        return (0, 0, 0);
    }
    // 脱敏断路器打开：整轮总结跳过。否则逐候选会各烧一次 attempts
    // （deid 故障按 cooldown 重试，与服务是否可用无关，不该惩罚邮件条目）。
    if config.deid.enabled && crate::ai::deid_breaker_open(&config.deid.base_url) {
        eprintln!("[triage] deid 断路器冷却中，跳过本轮总结阶段");
        return (0, 0, 0);
    }
    let Ok(db) = crate::database::service() else {
        return (0, 0, 0);
    };
    let now = now_epoch_secs();
    let cutoff = now.saturating_sub(i64::from(triage.scope_days) * 86_400);
    let retry_before = now.saturating_sub(TRIAGE_RETRY_COOLDOWN_SECS);
    let transient_before = now.saturating_sub(TRIAGE_TRANSIENT_COOLDOWN_SECS);
    let Ok(candidates) = db
        .read(move |store| {
            store.list_ai_summary_candidates(
                cutoff,
                retry_before,
                transient_before,
                TRIAGE_MAX_ATTEMPTS,
                SUMMARY_CANDIDATE_LIMIT,
            )
        })
        .await
    else {
        return (0, 0, 0);
    };
    if candidates.is_empty() {
        return (0, 0, 0);
    }
    let semaphore = Arc::new(Semaphore::new(triage.llm_concurrency.max(1) as usize));
    let mut tasks = Vec::with_capacity(candidates.len());
    for message_id in candidates {
        let semaphore = Arc::clone(&semaphore);
        tasks.push(crate::platform::spawn(async move {
            let Ok(_permit) = semaphore.acquire_owned().await else {
                return SummaryItemOutcome::Failed;
            };
            summarize_candidate(message_id, auto_summary_gate_open).await
        }));
    }
    let mut done = 0;
    let mut failed = 0;
    let mut paused = 0;
    for task in tasks {
        match task.await {
            Ok(SummaryItemOutcome::Done) => done += 1,
            Ok(SummaryItemOutcome::Paused) => paused += 1,
            _ => failed += 1,
        }
    }
    (done, failed, paused)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_auto_enabled_requires_both_switches() {
        let mut config = AppConfig::default();
        config.ai_triage.auto_summary_enabled = true;
        assert!(!summary_auto_enabled(&config), "llm 未启用不得放行");
        config.llm.enabled = true;
        assert!(summary_auto_enabled(&config));
        config.ai_triage.auto_summary_enabled = false;
        assert!(!summary_auto_enabled(&config), "自动开关关闭即暂停");
    }

    #[tokio::test]
    async fn paused_candidate_skips_llm_and_does_not_record_failure() {
        // 门关闭：候选直接 Paused，不触碰 DB/LLM（summarize_and_persist 未执行，
        // 无 message_ai_summaries 记录、attempts 不增加）。
        fn closed() -> bool {
            false
        }
        let outcome = summarize_candidate(Uuid::new_v4(), closed).await;
        assert_eq!(outcome, SummaryItemOutcome::Paused);
    }
}

#[cfg(test)]
#[path = "b5b_summary_stage.rs"]
mod b5b_summary_stage;
