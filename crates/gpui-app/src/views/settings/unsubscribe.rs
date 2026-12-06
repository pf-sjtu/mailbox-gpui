#[cfg(feature = "ui-harness")]
#[path = "../../harness/b3_unsubscribe.rs"]
mod b3_fixture;

use super::unsubscribe_links::Link;
use super::{
    SettingsView,
    widgets::{Job, TaskKind, column, row},
};
use crate::views::ui::{confirmation::FocusCycle, feedback};
use gpui_kit::{Context, Div, IntoElement, ParentElement, Styled, Window, div, px};
use mailbox_service::{
    ai::llm_config_get,
    unsubscribe::{
        UnsubJobStatus, UnsubscribeExcludeKeywordsSetDto, UnsubscribeScanStatusDto,
        UnsubscribeScanStatusRequestDto, unsubscribe_exclude_keywords_get,
        unsubscribe_exclude_keywords_set, unsubscribe_scan_cancel, unsubscribe_scan_latest,
        unsubscribe_scan_start, unsubscribe_scan_status,
    },
};
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Unsubscribe {
    pub(super) scan: Option<UnsubscribeScanStatusDto>,
    pub(super) selection: HashSet<String>,
    pub(super) confirmation: Vec<Link>,
    pub(super) confirm_focus: Option<FocusCycle>,
    pub(super) receipts: Vec<(String, bool)>,
    keyword_ready: bool,
    pub(super) filter: String,
    pub(super) filter_open: bool,
    scan_observed_at: Option<Instant>,
}

impl SettingsView {
    pub(super) fn local_unsubscribe_running(&self) -> bool {
        self.busy("unsub-start") || self.form.unsubscribe.scan.as_ref().is_some_and(running)
    }

    fn read_exclusions(&mut self, w: &Window, cx: &Context<Self>) {
        self.blocking(
            "unsub-exclusion-load",
            TaskKind::Read,
            unsubscribe_exclude_keywords_get,
            w,
            cx,
            |this, state, w, cx| {
                this.set_field("unsub-keywords", state.keywords.join(", "), w, cx);
                this.form.unsubscribe.keyword_ready = true;
            },
        );
    }

    fn resume_scan(&mut self, w: &Window, cx: &Context<Self>) {
        self.blocking(
            "unsub-resume",
            TaskKind::Read,
            unsubscribe_scan_latest,
            w,
            cx,
            |this, state, _, _| {
                this.form.unsubscribe.scan_observed_at = state
                    .as_ref()
                    .filter(|scan| running(scan))
                    .map(|_| Instant::now());
                this.form.unsubscribe.scan = state;
                this.form.unsubscribe.selection.clear();
                this.form.unsubscribe.confirmation.clear();
                this.jobs.remove("unsub-poll");
            },
        );
    }

    pub(super) fn start_scan(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy("unsub-resume") || self.busy("llm-save") {
            return;
        }
        let unavailable = self.local(
            "当前退订服务会使用已授权的 AI。关闭 LLM 后可启动纯本地扫描。",
            "The scanner can use authorized AI. Turn off LLM in settings to run a local-only scan.",
        );
        self.blocking(
            "unsub-start",
            TaskKind::Action,
            move || {
                let llm = llm_config_get()?;
                if llm.enabled && llm.privacy_notice_acknowledged {
                    return Err(unavailable.to_owned());
                }
                let job = unsubscribe_scan_start()?;
                unsubscribe_scan_status(UnsubscribeScanStatusRequestDto { job_id: job.job_id })
            },
            w,
            cx,
            |this, state, _, _| {
                this.jobs.remove("unsub-poll");
                this.form.unsubscribe.scan_observed_at = Some(Instant::now());
                this.form.unsubscribe.scan = Some(state);
                this.form.unsubscribe.selection.clear();
                this.form.unsubscribe.confirmation.clear();
                this.form.unsubscribe.receipts.clear();
            },
        );
    }

    fn poll_scan(&mut self, job_id: String, w: &Window, cx: &Context<Self>) {
        self.run(
            "unsub-poll",
            TaskKind::Read,
            async move {
                tokio::time::sleep(Duration::from_millis(700)).await;
                tokio::task::spawn_blocking(move || {
                    unsubscribe_scan_status(UnsubscribeScanStatusRequestDto { job_id })
                })
                .await
                .map_err(|err| err.to_string())?
            },
            w,
            cx,
            |this, state, _, _| {
                if this
                    .form
                    .unsubscribe
                    .scan
                    .as_ref()
                    .is_some_and(|scan| scan.job_id == state.job_id)
                {
                    this.form.unsubscribe.scan = Some(state);
                }
            },
        );
    }

    pub(super) fn unsubscribe_page(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        if !self.jobs.contains_key("unsub-exclusion-load") {
            self.read_exclusions(w, cx);
        }
        if !self.jobs.contains_key("unsub-resume") {
            self.resume_scan(w, cx);
        }
        if let Some(scan) = &self.form.unsubscribe.scan
            && running(scan)
            && !matches!(self.jobs.get("unsub-poll"), Some(Job::Failed(_)))
        {
            self.poll_scan(scan.job_id.clone(), w, cx);
        }
        let keywords = self.keyword_controls(w, cx);
        let filter = self.field(
            "unsub-filter",
            self.local(
                "按主题、发件人或域名筛选",
                "Filter by subject, sender or domain",
            ),
            false,
            w,
            cx,
        );
        column()
            .child(self.scan_controls(cx))
            .child(self.candidate_controls(filter, cx))
            .child(self.setting_card(
                "unsub-keywords-save",
                self.local("排除关键词", "Excluded keywords"),
                "",
                keywords,
            ))
    }

    fn keyword_controls(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        if !self.form.unsubscribe.keyword_ready {
            return self.unavailable(
                "unsub-exclusion-load",
                self.button(
                    "unsub-keyword-retry",
                    self.local("重试读取", "Retry loading"),
                    false,
                    |this, w, cx| this.read_exclusions(w, cx),
                    cx,
                ),
            );
        }
        let action = self.button(
            "unsub-keyword-save-btn",
            self.local("保存排除词", "Save exclusions"),
            false,
            |this, w, cx| {
                let keywords = this
                    .value("unsub-keywords", cx)
                    .split([',', '，', '\n'])
                    .map(str::trim)
                    .filter(|text| !text.is_empty())
                    .map(str::to_owned)
                    .collect();
                this.blocking(
                    "unsub-keywords-save",
                    TaskKind::Save,
                    move || {
                        unsubscribe_exclude_keywords_set(UnsubscribeExcludeKeywordsSetDto {
                            keywords,
                        })
                    },
                    w,
                    cx,
                    |this, saved, w, cx| {
                        this.set_field("unsub-keywords", saved.keywords.join(", "), w, cx);
                    },
                );
            },
            cx,
        );
        #[cfg(feature = "ui-harness")]
        let action = crate::harness::control_target("unsub-keyword-save-btn", action);
        self.field_with_action(
            "unsub-keywords",
            self.local("以逗号分隔", "Separate terms with commas"),
            action.into_any_element(),
            w,
            cx,
        )
    }

    pub(super) fn scan_controls(&self, cx: &Context<Self>) -> Div {
        let mut controls = div().flex().flex_col().gap(px(crate::theme::SPACING[2]));
        if matches!(self.jobs.get("unsub-cancel"), Some(Job::Failed(_))) {
            controls = controls.child(self.feedback("unsub-cancel"));
        }
        let mut actions = row();
        let scan = self.form.unsubscribe.scan.as_ref();
        if let Some(scan) = scan.filter(|scan| running(scan)) {
            let id = scan.job_id.clone();
            let cancel = self.button(
                "unsub-cancel-btn",
                self.local("取消扫描", "Cancel scan"),
                false,
                move |this, w, cx| {
                    let request = UnsubscribeScanStatusRequestDto { job_id: id.clone() };
                    this.blocking(
                        "unsub-cancel",
                        TaskKind::Action,
                        move || unsubscribe_scan_cancel(request),
                        w,
                        cx,
                        |this, _, _, _| {
                            this.jobs.remove("unsub-poll");
                        },
                    );
                },
                cx,
            );
            actions = actions.child(feedback::long_task(
                self.snapshot
                    .i18n
                    .text("native.b3.scanningForUnsubscribeLinks"),
                self.form
                    .unsubscribe
                    .scan_observed_at
                    .map_or(Duration::ZERO, |at| at.elapsed()),
                feedback::TaskProgress::new(
                    u64::from(scan.current),
                    (scan.total > 0).then_some(u64::from(scan.total)),
                ),
                cancel.into_any_element(),
                self.snapshot.theme,
            ));
        } else if self.visible_unsubscribe_candidates() {
            actions = actions.child(self.button(
                "unsub-start-btn",
                self.local("重新扫描", "Scan again"),
                true,
                Self::start_scan,
                cx,
            ));
        }
        if self.local_unsubscribe_running() || self.visible_unsubscribe_candidates() {
            controls = controls.child(actions);
        }
        if let Some(scan) = scan {
            if scan.status == UnsubJobStatus::Cancelled {
                controls = controls.child(self.hint(self.local("已取消", "Cancelled")));
            }
            if let Some(data) = &scan.result {
                controls = controls.child(self.hint(format!(
                    "{} {} · {} {} · {} {}",
                    self.local("扫描", "Scanned"),
                    data.scanned,
                    self.local("缺正文", "Missing body"),
                    data.missing_body,
                    self.local("排除", "Excluded"),
                    data.excluded,
                )));
            }
        }
        controls
    }

    pub(super) fn unsubscribe_diagnostic(&self) -> Option<&str> {
        ["unsub-start", "unsub-resume", "unsub-poll"]
            .iter()
            .find_map(|id| match self.jobs.get(id) {
                Some(Job::Failed(error)) => Some(error.as_str()),
                _ => None,
            })
            .or_else(|| self.form.unsubscribe.scan.as_ref()?.error.as_deref())
    }

    pub(super) fn unsubscribe_failed(&self) -> bool {
        ["unsub-start", "unsub-resume", "unsub-poll"]
            .iter()
            .any(|id| matches!(self.jobs.get(id), Some(Job::Failed(_))))
            || self
                .form
                .unsubscribe
                .scan
                .as_ref()
                .is_some_and(|scan| scan.status == UnsubJobStatus::Failed)
    }
}

fn running(scan: &UnsubscribeScanStatusDto) -> bool {
    matches!(
        scan.status,
        UnsubJobStatus::Queued | UnsubJobStatus::Running
    )
}
