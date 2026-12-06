//! 性能监控埋点。
//!
//! 提供全局 `MetricsCollector`，在关键路径记录操作耗时。
//! 无外部依赖，使用 `std::time::Instant` + `Arc<Mutex<>>` 保证线程安全。

use std::{
    collections::VecDeque,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

/// 单条性能记录。
#[derive(Debug, Clone)]
pub struct MetricRecord {
    /// 操作名称（如 `"imap.connect"`, `"sync.folder"`, `"search.advanced"`）。
    pub name: String,
    /// 操作耗时。
    pub duration: Duration,
    /// 记录时间戳（距收集器启动的单调时长）。
    pub elapsed: Duration,
    /// 操作是否成功。
    pub success: bool,
}

/// 全局性能收集器，内部使用环形缓冲区，线程安全。
#[derive(Debug)]
pub struct MetricsCollector {
    started_at: Instant,
    inner: Mutex<MetricsInner>,
}

#[derive(Debug)]
struct MetricsInner {
    records: VecDeque<MetricRecord>,
    capacity: usize,
}

impl MetricsCollector {
    /// 创建指定容量的收集器。
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            started_at: Instant::now(),
            inner: Mutex::new(MetricsInner {
                records: VecDeque::with_capacity(capacity.min(4096)),
                capacity,
            }),
        }
    }

    /// 记录一次操作耗时。
    pub fn record(&self, name: &str, duration: Duration, success: bool) {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if inner.records.len() >= inner.capacity {
            inner.records.pop_front();
        }
        inner.records.push_back(MetricRecord {
            name: name.to_owned(),
            duration,
            elapsed: self.started_at.elapsed(),
            success,
        });
    }

    /// 返回最近 `n` 条记录（按时间升序）。
    pub fn get_metrics(&self, n: usize) -> Vec<MetricRecord> {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let len = inner.records.len();
        inner
            .records
            .iter()
            .skip(len.saturating_sub(n))
            .cloned()
            .collect()
    }

    /// 返回指定操作名的最近 `n` 条记录。
    pub fn get_metrics_by_name(&self, name: &str, n: usize) -> Vec<MetricRecord> {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner
            .records
            .iter()
            .filter(|r| r.name == name)
            .rev()
            .take(n)
            .cloned()
            .collect()
    }

    /// 返回指定操作名的统计摘要。
    pub fn summary(&self, name: &str) -> MetricsSummary {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let durations: Vec<Duration> = inner
            .records
            .iter()
            .filter(|r| r.name == name)
            .map(|r| r.duration)
            .collect();
        let success_count = inner
            .records
            .iter()
            .filter(|r| r.name == name && r.success)
            .count();
        let fail_count = durations.len() - success_count;

        if durations.is_empty() {
            return MetricsSummary {
                name: name.to_owned(),
                count: 0,
                success_count: 0,
                fail_count: 0,
                min: Duration::ZERO,
                max: Duration::ZERO,
                mean: Duration::ZERO,
                p50: Duration::ZERO,
                p95: Duration::ZERO,
                p99: Duration::ZERO,
            };
        }

        let mut sorted = durations.clone();
        sorted.sort();
        let sum: Duration = sorted.iter().sum();

        MetricsSummary {
            name: name.to_owned(),
            count: sorted.len(),
            success_count,
            fail_count,
            min: sorted[0],
            max: sorted[sorted.len() - 1],
            mean: sum / u32::try_from(sorted.len()).unwrap_or(u32::MAX),
            p50: percentile(&sorted, 0.50),
            p95: percentile(&sorted, 0.95),
            p99: percentile(&sorted, 0.99),
        }
    }

    /// 清空所有记录。
    pub fn clear(&self) {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.records.clear();
    }

    /// 返回当前记录数。
    pub fn len(&self) -> usize {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.records.len()
    }

    /// 是否没有任何记录。
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// 操作统计摘要。
#[derive(Debug, Clone)]
pub struct MetricsSummary {
    /// 操作名称。
    pub name: String,
    /// 总调用次数。
    pub count: usize,
    /// 成功次数。
    pub success_count: usize,
    /// 失败次数。
    pub fail_count: usize,
    /// 最短耗时。
    pub min: Duration,
    /// 最长耗时。
    pub max: Duration,
    /// 平均耗时。
    pub mean: Duration,
    /// P50 耗时。
    pub p50: Duration,
    /// P95 耗时。
    pub p95: Duration,
    /// P99 耗时。
    pub p99: Duration,
}

fn percentile(sorted: &[Duration], p: f64) -> Duration {
    if sorted.is_empty() {
        return Duration::ZERO;
    }
    // 环形缓冲容量 ≤4096,usize→f64 与 floor 后回转都在安全范围内。
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    let idx = ((sorted.len() as f64 - 1.0) * p).floor().max(0.0) as usize;
    sorted[idx.min(sorted.len() - 1)]
}

/// 全局收集器单例。
fn global_collector() -> &'static MetricsCollector {
    static INSTANCE: OnceLock<MetricsCollector> = OnceLock::new();
    INSTANCE.get_or_init(|| MetricsCollector::new(2048))
}

/// 便捷入口：记录操作到全局收集器。
pub fn record_operation(name: &str, duration: Duration, success: bool) {
    global_collector().record(name, duration, success);
}

/// 便捷入口：获取全局收集器最近 N 条记录。
#[must_use]
pub fn get_metrics(n: usize) -> Vec<MetricRecord> {
    global_collector().get_metrics(n)
}

/// 返回与全局性能记录共用的单调时钟。
#[must_use]
pub fn metrics_elapsed() -> Duration {
    global_collector().started_at.elapsed()
}

/// 便捷入口：获取全局收集器指定操作的统计摘要。
#[must_use]
pub fn get_summary(name: &str) -> MetricsSummary {
    global_collector().summary(name)
}

/// 计时器辅助结构体。
///
/// # 用法
/// ```ignore
/// let timer = metrics::Timer::start();
/// // ... 执行操作 ...
/// timer.record("imap.connect", true);
/// ```
pub struct Timer {
    start: Instant,
}

impl Timer {
    /// 开始计时。
    #[must_use]
    pub fn start() -> Self {
        Self {
            start: Instant::now(),
        }
    }

    /// 结束计时并记录到全局收集器。记录本身是主作用,返回耗时仅供顺带使用。
    #[allow(clippy::must_use_candidate)]
    pub fn record(&self, name: &str, success: bool) -> Duration {
        let duration = self.start.elapsed();
        record_operation(name, duration, success);
        duration
    }

    /// 返回已用时间（不记录）。
    #[must_use]
    pub fn elapsed(&self) -> Duration {
        self.start.elapsed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_share_a_monotonic_time_origin() {
        let collector = MetricsCollector::new(2);
        collector.record("start", Duration::ZERO, true);
        let after_first = Instant::now();
        std::thread::sleep(Duration::from_millis(15));
        let separation = after_first.elapsed();
        collector.record("finish", Duration::ZERO, true);
        let records = collector.get_metrics(2);
        assert!(records[1].elapsed >= records[0].elapsed + separation);
    }

    #[test]
    fn record_and_retrieve() {
        let c = MetricsCollector::new(10);
        c.record("test.op", Duration::from_millis(10), true);
        c.record("test.op", Duration::from_millis(20), true);
        c.record("other.op", Duration::from_millis(5), true);

        let metrics = c.get_metrics(10);
        assert_eq!(metrics.len(), 3);
        assert_eq!(metrics[0].name, "test.op");
        assert_eq!(metrics[2].name, "other.op");
    }

    #[test]
    fn capacity_overflow() {
        let c = MetricsCollector::new(3);
        for i in 0..5 {
            c.record("op", Duration::from_millis(i), true);
        }
        let metrics = c.get_metrics(10);
        assert_eq!(metrics.len(), 3);
        assert_eq!(metrics[0].duration, Duration::from_millis(2));
    }

    #[test]
    fn summary_stats() {
        let c = MetricsCollector::new(100);
        for i in 1..=100 {
            c.record("latency", Duration::from_millis(i), i != 50);
        }
        let s = c.summary("latency");
        assert_eq!(s.count, 100);
        assert_eq!(s.success_count, 99);
        assert_eq!(s.fail_count, 1);
        assert_eq!(s.min, Duration::from_millis(1));
        assert_eq!(s.max, Duration::from_millis(100));
        assert_eq!(s.p50, Duration::from_millis(50));
    }

    #[test]
    fn filter_by_name() {
        let c = MetricsCollector::new(100);
        c.record("a", Duration::from_millis(1), true);
        c.record("b", Duration::from_millis(2), true);
        c.record("a", Duration::from_millis(3), true);
        let a_only = c.get_metrics_by_name("a", 10);
        assert_eq!(a_only.len(), 2);
        assert!(a_only.iter().all(|r| r.name == "a"));
    }

    #[test]
    fn timer_record() {
        let timer = Timer::start();
        let elapsed = timer.record("timer.test", true);
        assert!(elapsed >= Duration::ZERO);
    }

    #[test]
    fn clear_resets() {
        let c = MetricsCollector::new(10);
        c.record("x", Duration::from_millis(1), true);
        assert_eq!(c.len(), 1);
        c.clear();
        assert_eq!(c.len(), 0);
    }
}
