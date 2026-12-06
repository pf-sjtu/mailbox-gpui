//! Jev 评分 worker：事件唤醒 + 心跳周期扫描，与主 AI 分诊流水线并行且互不干扰。

use super::*;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::Duration;
use tokio::sync::Notify;

/// 新邮件落库 / 正文落库 / `jev_rank_now` 后戳醒；worker 另有心跳兜底覆盖漏戳路径。
pub(crate) static JEV_WAKE: Notify = Notify::const_new();

/// 一轮执行重入保护。
static JEV_RUNNING: AtomicBool = AtomicBool::new(false);
/// 执行期间又被唤醒的标记（收尾后立即再跑一轮）。
static JEV_WAKE_PENDING: AtomicBool = AtomicBool::new(false);
/// 最近一轮完成时间（0 = 尚未跑过）。
static JEV_LAST_ROUND: AtomicI64 = AtomicI64::new(0);
/// 最近一轮结果 `(写入, 跳过, 失败)`。
static JEV_LAST_OUTCOME: std::sync::Mutex<(u32, u32, u32)> = std::sync::Mutex::new((0, 0, 0));

/// 流水线是否正在执行一轮。
pub(crate) fn jev_is_running() -> bool {
    JEV_RUNNING.load(Ordering::Acquire)
}

/// 最近一轮完成的 epoch 秒。
pub(crate) fn jev_last_round_epoch() -> Option<i64> {
    match JEV_LAST_ROUND.load(Ordering::Acquire) {
        0 => None,
        value => Some(value),
    }
}

/// 最近一轮结果 `(写入, 跳过, 失败)`。
pub(crate) fn jev_last_outcome() -> (u32, u32, u32) {
    JEV_LAST_OUTCOME.lock().map_or((0, 0, 0), |guard| *guard)
}

/// 在 main setup 启动后台 worker（`--observe-runtime` 模式不启动）。
pub(crate) fn spawn_jev_worker() {
    crate::platform::spawn(async {
        // 启动延迟：让首轮同步先落库，避免空跑一轮。
        tokio::time::sleep(Duration::from_secs(45)).await;
        JEV_WAKE.notify_one();
        loop {
            let sweep = AppConfig::load_default().map_or(300, |config| {
                config.jev.sweep_interval_secs.clamp(30, 3_600)
            });
            tokio::select! {
                () = JEV_WAKE.notified() => {}
                () = tokio::time::sleep(Duration::from_secs(sweep)) => {}
            }
            if crate::app_lock_blocks_background_work() {
                continue;
            }
            let Ok(config) = AppConfig::load_default() else {
                continue;
            };
            if !config.jev.enabled {
                continue;
            }
            // 脱敏总开关关闭时，判定网关仍可正常外发（deid 只是可选加固）；
            // 但主 LLM 隐私声明未确认则一律不外发。
            if !config.llm.privacy_notice_acknowledged {
                continue;
            }
            if JEV_RUNNING.swap(true, Ordering::AcqRel) {
                JEV_WAKE_PENDING.store(true, Ordering::Release);
                continue;
            }
            loop {
                JEV_WAKE_PENDING.store(false, Ordering::Release);
                let outcome = run_jev_round(&config).await;
                JEV_LAST_ROUND.store(now_epoch_secs(), Ordering::Release);
                if let Ok(mut guard) = JEV_LAST_OUTCOME.lock() {
                    *guard = (
                        u32::try_from(outcome.written).unwrap_or(u32::MAX),
                        u32::try_from(outcome.skipped).unwrap_or(u32::MAX),
                        u32::try_from(outcome.failed).unwrap_or(u32::MAX),
                    );
                }
                if outcome.written > 0 || outcome.failed > 0 {
                    eprintln!(
                        "[jev] written={} skipped={} failed={}",
                        outcome.written, outcome.skipped, outcome.failed
                    );
                }
                if !JEV_WAKE_PENDING.swap(false, Ordering::AcqRel)
                    || crate::app_lock_blocks_background_work()
                {
                    break;
                }
            }
            JEV_RUNNING.store(false, Ordering::Release);
        }
    });
}
