//! 有界进程内后台记录。按固定职责聚合，不收集账户、邮件或异常正文。

use serde::Serialize;
use std::sync::Mutex;

/// 后台任务的固定职责。
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Worker {
    /// 自动同步调度。
    Scheduler,
    /// 交付邮件通知。
    Notifications,
    /// 重放发件队列。
    Outbox,
    /// 执行定时发送。
    ScheduledSend,
    /// 恢复到期邮件。
    Snooze,
    /// 维护本机邮件存储。
    Maintenance,
    /// 执行 AI 分诊。
    Triage,
}

const WORKERS: [Worker; 7] = [
    Worker::Scheduler,
    Worker::Notifications,
    Worker::Outbox,
    Worker::ScheduledSend,
    Worker::Snooze,
    Worker::Maintenance,
    Worker::Triage,
];

#[derive(Clone, Copy)]
pub(crate) enum Wake {
    Startup,
    Signal,
    Timer,
}

#[derive(Clone, Copy)]
pub(crate) enum Round {
    Items(usize),
    Completed,
    Skipped,
    Failed,
}

/// 按后台职责累计的运行次数及处理量。
#[derive(Clone, Copy, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    /// 启动时唤醒次数。
    pub startup_wakeups: u64,
    /// 收到事件信号时唤醒次数。
    pub signal_wakeups: u64,
    /// 定时器唤醒次数。
    pub timer_wakeups: u64,
    /// 最近一次唤醒距指标计时开始的毫秒数。
    pub last_wake_elapsed_ms: Option<u64>,
    /// 完成的轮数。
    pub completed_rounds: u64,
    /// 完成时无条目可处理的轮数。
    pub empty_rounds: u64,
    /// 跳过的轮数。
    pub skipped_rounds: u64,
    /// 失败的轮数。
    pub failed_rounds: u64,
    /// 累计处理条目数。
    pub processed_items: u64,
}

impl Totals {
    fn wake(&mut self, cause: Wake, at_ms: u64) {
        let counter = match cause {
            Wake::Startup => &mut self.startup_wakeups,
            Wake::Signal => &mut self.signal_wakeups,
            Wake::Timer => &mut self.timer_wakeups,
        };
        *counter = counter.saturating_add(1);
        self.last_wake_elapsed_ms = Some(at_ms);
    }

    fn finish(&mut self, outcome: Round) {
        let counter = match outcome {
            Round::Items(count) => {
                if count == 0 {
                    self.empty_rounds = self.empty_rounds.saturating_add(1);
                }
                self.processed_items = self
                    .processed_items
                    .saturating_add(u64::try_from(count).unwrap_or(u64::MAX));
                &mut self.completed_rounds
            }
            Round::Completed => &mut self.completed_rounds,
            Round::Skipped => &mut self.skipped_rounds,
            Round::Failed => &mut self.failed_rounds,
        };
        *counter = counter.saturating_add(1);
    }
}

/// 后台任务活动记录。
#[derive(Serialize)]
pub struct WorkerActivity {
    /// 后台任务。
    pub worker: Worker,
    /// 合计。
    #[serde(flatten)]
    pub totals: Totals,
}

static COUNTERS: std::sync::LazyLock<Mutex<[Totals; WORKERS.len()]>> =
    std::sync::LazyLock::new(|| Mutex::new([Totals::default(); WORKERS.len()]));

pub(crate) fn wake(worker: Worker, cause: Wake) {
    let mut totals = COUNTERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let at_ms = u64::try_from(mailbox_core::metrics_elapsed().as_millis()).unwrap_or(u64::MAX);
    totals[worker as usize].wake(cause, at_ms);
}

pub(crate) fn finish(worker: Worker, outcome: Round) {
    COUNTERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)[worker as usize]
        .finish(outcome);
}

pub(crate) fn snapshot() -> Vec<WorkerActivity> {
    let totals = *COUNTERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    WORKERS
        .iter()
        .map(|&worker| WorkerActivity {
            worker,
            totals: totals[worker as usize],
        })
        .collect()
}

#[test]
fn reports_known_empty_scans_without_conflating_skips_or_unknown_item_counts() {
    let mut stats = Totals::default();
    stats.wake(Wake::Startup, 2);
    stats.wake(Wake::Timer, 60_000);
    stats.wake(Wake::Signal, 60_045);
    for round in [
        Round::Skipped,
        Round::Failed,
        Round::Completed,
        Round::Items(0),
        Round::Items(8),
    ] {
        stats.finish(round);
    }
    assert_eq!(stats.startup_wakeups, 1);
    assert_eq!(stats.timer_wakeups, 1);
    assert_eq!(stats.signal_wakeups, 1);
    assert_eq!(stats.last_wake_elapsed_ms, Some(60_045));
    assert_eq!(stats.skipped_rounds, 1);
    assert_eq!(stats.failed_rounds, 1);
    assert_eq!(stats.completed_rounds, 3);
    assert_eq!(stats.empty_rounds, 1);
    assert_eq!(stats.processed_items, 8);
}
