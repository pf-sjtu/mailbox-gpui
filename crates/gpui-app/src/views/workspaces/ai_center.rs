//! AI 收件箱摘要、缓存和后台任务状态。

mod render;

use std::time::{Duration, Instant};

use chrono::{Days, Local, TimeZone};
use gpui_kit::{Context, Window};
use mailbox_service::{
    ai::{
        ai_cancel, ai_inbox_summary_cached, ai_inbox_summary_start, ai_job_status, llm_config_get,
        triage::commands::{ai_triage_config_get, ai_triage_run_now},
    },
    dtos::{AiInboxSummaryStartRequestDto, AiJobRequestDto, AiJobStatusDto, LlmConfigStatusDto},
};
use serde::Deserialize;

use super::{
    WorkspaceRoute, WorkspacesView,
    ai_cleanup::Cleanup,
    widgets::{column, row},
};

#[derive(Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "分区、后台任务更新、缓存时效与分诊偏好互相独立"
)]
pub(super) struct AiCenter {
    pub(super) cleanup: Cleanup,
    pub(super) show_cleanup: bool,
    pub(super) job_id: Option<String>,
    pub(super) job_dirty: bool,
    job: Option<AiJobStatusDto>,
    pub(super) gate: Option<ModelGate>,
    triage_enabled: bool,
    observed_at: Option<Instant>,
    report: Option<SummaryReport>,
    fresh: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ModelGate {
    Consent,
    Model,
    Ready,
}

fn model_gate(config: &LlmConfigStatusDto) -> ModelGate {
    if !config.enabled || !config.privacy_notice_acknowledged {
        return ModelGate::Consent;
    }
    let present = |field: Option<&str>| field.is_some_and(|value| !value.trim().is_empty());
    if !present(config.base_url.as_deref())
        || !present(config.model.as_deref())
        || (config.requires_api_key && !config.has_api_key)
    {
        return ModelGate::Model;
    }
    ModelGate::Ready
}

fn batch_progress(progress: Option<&str>) -> Option<(u64, u64)> {
    let (completed, total) = progress?.strip_prefix("分析 batch ")?.split_once('/')?;
    let completed = completed.parse().ok()?;
    let total = total.parse().ok()?;
    (total > 0 && completed <= total).then_some((completed, total))
}

#[cfg(test)]
mod tests {
    use super::{LlmConfigStatusDto, ModelGate, batch_progress, model_gate};

    #[test]
    fn consent_then_model_configuration_gate_summary() {
        let mut model = LlmConfigStatusDto {
            enabled: true,
            privacy_notice_acknowledged: false,
            base_url: Some("https://model.example.test/v1".to_owned()),
            model: Some("summary".to_owned()),
            max_tokens: 512,
            temperature: "0.3".to_owned(),
            timeout_secs: 30,
            summarize_max_input_chars: 6_000,
            has_api_key: false,
            requires_api_key: true,
        };
        assert_eq!(model_gate(&model), ModelGate::Consent);
        model.privacy_notice_acknowledged = true;
        assert_eq!(model_gate(&model), ModelGate::Model);
        model.has_api_key = true;
        assert_eq!(model_gate(&model), ModelGate::Ready);
        model.model = Some(" ".to_owned());
        assert_eq!(model_gate(&model), ModelGate::Model);
    }

    #[test]
    fn percentages_require_known_valid_batch_bounds() {
        assert_eq!(batch_progress(Some("分析 batch 2/6")), Some((2, 6)));
        assert_eq!(batch_progress(Some("分析 batch 7/6")), None);
        assert_eq!(batch_progress(Some("分析 batch 0/0")), None);
        assert_eq!(batch_progress(Some("本地脱敏…")), None);
        assert_eq!(batch_progress(None), None);
    }
}

#[derive(Deserialize)]
struct SummaryReport {
    title: String,
    overview: String,
    #[serde(default)]
    items: Vec<SummaryItem>,
    meta: SummaryMeta,
    deid: Option<String>,
}

#[derive(Deserialize)]
struct SummaryItem {
    title: String,
    detail: String,
    #[serde(default)]
    refs: Vec<String>,
}

#[derive(Deserialize)]
struct SummaryMeta {
    generated_at_epoch: i64,
    included: u32,
    skipped_no_body: u32,
    truncated_any: bool,
    message_index: Vec<SummaryReference>,
}

#[derive(Deserialize)]
struct SummaryReference {
    r#ref: String,
    message_id: String,
    subject: String,
}

impl WorkspacesView {
    pub(super) fn load_ai(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.ai.show_cleanup {
            self.load_cleanup(window, cx);
        } else {
            self.load_summary(window, cx);
        }
    }

    fn load_summary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.idle() {
            return;
        }
        self.ai.gate = None;
        self.ai.triage_enabled = false;
        self.read_blocking(
            || {
                let gate = llm_config_get().map(|config| model_gate(&config))?;
                let triage = ai_triage_config_get()?;
                let cache = ai_inbox_summary_cached().and_then(|cached| {
                    let Some(cached) = cached else {
                        return Ok((None, false, None));
                    };
                    let report = if cached.report.is_null() {
                        None
                    } else {
                        Some(
                            serde_json::from_value::<SummaryReport>(cached.report)
                                .map_err(|error| error.to_string())?,
                        )
                    };
                    Ok((report, cached.is_fresh, cached.active_job_id))
                });
                Ok((gate, triage.auto_summary_enabled, cache))
            },
            |this, (gate, triage_enabled, cache), w, cx| {
                this.ai.gate = Some(gate);
                this.ai.triage_enabled = triage_enabled;
                let (report, fresh, active) = match cache {
                    Ok(cache) => cache,
                    Err(error) => {
                        this.report_list_error(error, cx);
                        return;
                    }
                };
                this.ai.report = report;
                this.ai.fresh = fresh;
                if let Some(id) = active {
                    this.observe_summary(id, w, cx);
                }
            },
            window,
            cx,
        );
    }

    fn start_summary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.writable() || self.ai.job_id.is_some() || self.ai.gate != Some(ModelGate::Ready) {
            return;
        }
        let now = Local::now();
        let week_start_epoch = now
            .date_naive()
            .checked_sub_days(Days::new(7))
            .and_then(|day| day.and_hms_opt(0, 0, 0))
            .and_then(|date| Local.from_local_datetime(&date).earliest())
            .map(|date| date.timestamp());
        self.blocking(
            move || {
                ai_inbox_summary_start(AiInboxSummaryStartRequestDto {
                    force: false,
                    week_start_epoch,
                    read_since_epoch: Some(now.timestamp() - 86_400),
                    utc_offset_secs: Some(i64::from(now.offset().local_minus_utc())),
                })
            },
            |this, started, w, cx| {
                this.observe_summary(started.job_id, w, cx);
            },
            window,
            cx,
        );
    }

    fn run_triage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.writable() && self.ai.gate == Some(ModelGate::Ready) && self.ai.triage_enabled {
            self.run(
                ai_triage_run_now(),
                |this, (), _, cx| {
                    this.tell(
                        this.snapshot
                            .i18n
                            .text("native.b3.backgroundTriageRequested"),
                        false,
                        cx,
                    );
                },
                window,
                cx,
            );
        }
    }

    fn observe_summary(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.ai.job_id.as_ref() != Some(&id) {
            self.ai.job = None;
            self.ai.observed_at = Some(Instant::now());
            self.ai.job_id = Some(id.clone());
            let executor = cx.background_executor().clone();
            cx.spawn_in(window, async move |weak, cx| {
                loop {
                    executor.timer(Duration::from_secs(1)).await;
                    let active = weak.update_in(cx, |this, _, cx| {
                        let active = this.ai.job_id.as_ref() == Some(&id);
                        if active && this.route == WorkspaceRoute::AiCenter {
                            cx.notify();
                        }
                        active
                    });
                    if !active.unwrap_or(false) {
                        break;
                    }
                }
            })
            .detach();
        }
        self.ai.job_dirty = true;
        self.refresh_job_if_pending(window, cx);
    }

    fn cancel_summary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.writable() {
            return;
        }
        let Some(job_id) = self.ai.job_id.clone() else {
            return;
        };
        self.blocking(
            move || ai_cancel(AiJobRequestDto { job_id }),
            Self::apply_job,
            window,
            cx,
        );
    }

    pub(super) fn refresh_job_if_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.idle() || !self.ai.job_dirty || self.route != WorkspaceRoute::AiCenter {
            return;
        }
        let Some(job_id) = self.ai.job_id.clone() else {
            return;
        };
        self.ai.job_dirty = false;
        self.blocking(
            move || ai_job_status(AiJobRequestDto { job_id }),
            Self::apply_job,
            window,
            cx,
        );
    }

    fn apply_job(&mut self, status: AiJobStatusDto, window: &mut Window, cx: &mut Context<Self>) {
        if self.ai.job_id.as_ref() != Some(&status.job_id) {
            return;
        }
        let pending = matches!(status.status.as_str(), "queued" | "running" | "pending");
        let finished = status.status == "succeeded";
        self.ai.job = Some(status);
        if !pending {
            self.ai.job_id = None;
            self.ai.observed_at = None;
            self.ai.job_dirty = false;
            if finished {
                self.load_summary(window, cx);
            }
        }
    }
}
