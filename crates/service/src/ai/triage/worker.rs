use super::*;
use crate::runtime::worker_telemetry::{self, Round, Wake, Worker};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::time::Duration;
use tokio::sync::Notify;

/// 同步插入新邮件 / 配置变更 / `ai_triage_run_now` 后戳醒流水线；
/// worker 另有 10min 兜底轮询覆盖漏戳路径。
pub(crate) static TRIAGE_WAKE: Notify = Notify::const_new();

/// 一轮执行重入保护。
static TRIAGE_RUNNING: AtomicBool = AtomicBool::new(false);
/// 一轮执行期间又被唤醒的标记（结束后立即再跑一轮）。
static TRIAGE_WAKE_PENDING: AtomicBool = AtomicBool::new(false);
/// 最近一轮完成时间，`ai_triage_status` 展示用（0 = 尚未跑过）。
static TRIAGE_LAST_ROUND: AtomicI64 = AtomicI64::new(0);

/// 流水线是否正在执行一轮。
pub(crate) fn triage_is_running() -> bool {
    TRIAGE_RUNNING.load(Ordering::Acquire)
}

/// 最近一轮完成的 epoch 秒。
pub(crate) fn triage_last_round_epoch() -> Option<i64> {
    match TRIAGE_LAST_ROUND.load(Ordering::Acquire) {
        0 => None,
        value => Some(value),
    }
}

/// 在 main setup 启动后台 worker（`--observe-runtime` 模式不启动）。
pub(crate) fn spawn_triage_worker() {
    crate::platform::spawn(async {
        // 启动延迟：让首轮同步与账户/DB 就绪后再开始扫描，随后自唤醒跑
        // 首轮（存量回填不依赖新邮件落库，不能干等下一次收信）。
        tokio::time::sleep(Duration::from_secs(30)).await;
        TRIAGE_WAKE.notify_one();
        let mut initial_wake = true;
        loop {
            let cause = tokio::select! {
                () = TRIAGE_WAKE.notified() => if initial_wake { Wake::Startup } else { Wake::Signal },
                () = tokio::time::sleep(Duration::from_mins(10)) => Wake::Timer,
            };
            initial_wake = false;
            worker_telemetry::wake(Worker::Triage, cause);
            if crate::app_lock_blocks_background_work() {
                worker_telemetry::finish(Worker::Triage, Round::Skipped);
                continue;
            }
            let Ok(config) = AppConfig::load_default() else {
                worker_telemetry::finish(Worker::Triage, Round::Failed);
                continue;
            };
            let triage = &config.ai_triage;
            if !triage.auto_download_enabled && !triage.auto_summary_enabled {
                worker_telemetry::finish(Worker::Triage, Round::Skipped);
                continue;
            }
            if TRIAGE_RUNNING.swap(true, Ordering::AcqRel) {
                // 已有轮次在执行：记下 pending，由执行中那轮收尾后再跑。
                TRIAGE_WAKE_PENDING.store(true, Ordering::Release);
                worker_telemetry::finish(Worker::Triage, Round::Skipped);
                continue;
            }
            loop {
                TRIAGE_WAKE_PENDING.store(false, Ordering::Release);
                run_triage_round(&config).await;
                worker_telemetry::finish(Worker::Triage, Round::Completed);
                TRIAGE_LAST_ROUND.store(now_epoch_secs(), Ordering::Release);
                // 轮末广播最新状态：设置页/阅读器无需手动刷新即可看到
                // 待办与失败计数变化。
                if let Some(dto) = current_triage_status(&config).await {
                    emit_triage_status(&dto);
                }
                if !TRIAGE_WAKE_PENDING.swap(false, Ordering::AcqRel)
                    || crate::app_lock_blocks_background_work()
                {
                    break;
                }
            }
            TRIAGE_RUNNING.store(false, Ordering::Release);
        }
    });
}

/// 一轮：先补正文，再总结。返回计数供状态/日志。
async fn run_triage_round(config: &AppConfig) {
    let Ok(paths) = AppPaths::default_paths() else {
        return;
    };
    let (bodies, bodies_failed) = run_body_stage(&config.ai_triage, &paths).await;
    let (summaries, summaries_failed, summaries_paused) =
        run_summary_stage(&config.ai_triage, config).await;
    eprintln!(
        "[triage] bodies={} summaries={} failed={} paused={}",
        bodies,
        summaries,
        bodies_failed.saturating_add(summaries_failed),
        summaries_paused
    );
}
