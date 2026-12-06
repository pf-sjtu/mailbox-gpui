//! AI 阶段采样。只有固定的链路、阶段、耗时和成功标志进入进程内环形缓冲。

use serde::Serialize;
use std::time::Instant;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Pipeline {
    Manual,
    Triage,
    Inbox,
}

impl Pipeline {
    fn name(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Triage => "triage",
            Self::Inbox => "inbox",
        }
    }

    pub(crate) fn measure(self, phase: Phase) -> Measurement {
        Measurement::new(Some(self), phase)
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Phase {
    LoadInput,
    HashInput,
    ArchiveLookup,
    ArchiveReuse,
    DetectorReady,
    Detect,
    PersistAndRender,
    Model,
    Restore,
}

impl Phase {
    fn name(self) -> &'static str {
        match self {
            Self::LoadInput => "load_input",
            Self::HashInput => "hash_input",
            Self::ArchiveLookup => "archive_lookup",
            Self::ArchiveReuse => "archive_reuse",
            Self::DetectorReady => "detector_ready",
            Self::Detect => "detect",
            Self::PersistAndRender => "persist_and_render",
            Self::Model => "model",
            Self::Restore => "restore",
        }
    }
}

fn metric_name(pipeline: Pipeline, phase: Phase) -> String {
    format!("ai.{}.{}", pipeline.name(), phase.name())
}

pub(crate) struct Measurement {
    start: Option<(Pipeline, Instant)>,
    phase: Phase,
    completed: bool,
}

impl Measurement {
    pub(crate) fn new(pipeline: Option<Pipeline>, phase: Phase) -> Self {
        Self {
            start: pipeline.map(|pipeline| (pipeline, Instant::now())),
            phase,
            completed: false,
        }
    }

    pub(crate) fn finish(mut self) {
        self.completed = true;
    }
}

impl Drop for Measurement {
    fn drop(&mut self) {
        if let Some((pipeline, start)) = self.start {
            mailbox_core::record_operation(
                &metric_name(pipeline, self.phase),
                start.elapsed(),
                self.completed,
            );
        }
    }
}

/// 阶段摘要。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhaseSummary {
    /// 处理流水线。
    pub pipeline: &'static str,
    /// 阶段。
    pub phase: &'static str,
    /// 样本列表。
    pub samples: usize,
    /// 失败项。
    pub failures: usize,
    /// 第 50 百分位耗时（微秒）。
    pub p50_micros: u128,
    /// 第 95 百分位耗时（微秒）。
    pub p95_micros: u128,
}

/// 汇总当前环形缓冲的已观测阶段。只对显式诊断请求计算百分位。
#[must_use]
pub fn ai_phase_metrics() -> Vec<PhaseSummary> {
    let phases = [
        Phase::LoadInput,
        Phase::HashInput,
        Phase::ArchiveLookup,
        Phase::ArchiveReuse,
        Phase::DetectorReady,
        Phase::Detect,
        Phase::PersistAndRender,
        Phase::Model,
        Phase::Restore,
    ];
    let mut report = Vec::new();
    for pipeline in [Pipeline::Manual, Pipeline::Triage, Pipeline::Inbox] {
        for phase in phases {
            let summary = mailbox_core::get_summary(&metric_name(pipeline, phase));
            if summary.count > 0 {
                report.push(PhaseSummary {
                    pipeline: pipeline.name(),
                    phase: phase.name(),
                    samples: summary.count,
                    failures: summary.fail_count,
                    p50_micros: summary.p50.as_micros(),
                    p95_micros: summary.p95.as_micros(),
                });
            }
        }
    }
    report
}

#[test]
fn stage_measurements_distinguish_pipeline_and_early_failure() {
    Pipeline::Inbox.measure(Phase::Model).finish();
    drop(Pipeline::Triage.measure(Phase::Model));
    let stats = ai_phase_metrics();
    assert!(
        stats.iter().any(|row| row.pipeline == "inbox"
            && row.phase == "model"
            && row.samples > row.failures)
    );
    assert!(
        stats
            .iter()
            .any(|row| row.pipeline == "triage" && row.phase == "model" && row.failures > 0)
    );
}
