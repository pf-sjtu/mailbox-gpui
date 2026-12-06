//! 界面呈现、摘要引用与任务反馈。
use super::{ModelGate, SummaryReport, WorkspacesView, batch_progress, column, row};
use crate::views::ui::{self, feedback, view_state};
use crate::views::workspaces::row_target::{self, ToolObject, ToolRowScope, ToolTarget};
use chrono::{Local, TimeZone};
use gpui_kit::{
    Context, Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div,
};
use std::{collections::HashMap, time::Duration};

impl WorkspacesView {
    pub(in crate::views::workspaces) fn render_ai(&self, cx: &Context<Self>) -> Div {
        let cleanup = self.ai.show_cleanup;
        column()
            .child(
                ui::segmented(self.snapshot.theme)
                    .id("ai-tool-tabs")
                    .role(gpui_kit::Role::RadioGroup)
                    .aria_label(self.snapshot.i18n.text("native.b3.aiTools"))
                    .self_start()
                    .child(self.on_control(
                        ui::segment(
                            "ai-summary-tab",
                            self.text("收件箱摘要", "Inbox summary"),
                            !cleanup,
                            self.snapshot.theme,
                        ),
                        self.idle(),
                        |this, w, cx| {
                            this.ai.show_cleanup = false;
                            this.refresh(false, w, cx);
                        },
                        cx,
                    ))
                    .child(self.on_control(
                        ui::segment(
                            "ai-cleanup-tab",
                            self.text("低分邮件清理", "Low-score cleanup"),
                            cleanup,
                            self.snapshot.theme,
                        ),
                        self.idle(),
                        |this, w, cx| {
                            this.ai.show_cleanup = true;
                            this.refresh(false, w, cx);
                        },
                        cx,
                    )),
            )
            .child(if cleanup {
                self.render_cleanup(cx)
            } else {
                self.render_summary(cx)
            })
    }

    #[expect(
        clippy::too_many_lines,
        reason = "视图按阅读顺序声明控件、状态和对应动作"
    )]
    fn render_summary(&self, cx: &Context<Self>) -> Div {
        let t = self.snapshot.theme;
        let generate = self.button(
            "ai-start",
            self.text("生成摘要", "Generate summary"),
            true,
            self.writable() && self.ai.job_id.is_none() && self.ai.gate == Some(ModelGate::Ready),
            Self::start_summary,
            cx,
        );
        let triage = self.button(
            "ai-run-triage",
            self.snapshot.i18n.text("native.b3.runTriage"),
            false,
            self.writable() && self.ai.gate == Some(ModelGate::Ready) && self.ai.triage_enabled,
            Self::run_triage,
            cx,
        );
        let mut body = column();
        if self.ai.job_id.is_some() {
            let status = self.ai.job.as_ref();
            let (completed, total) = batch_progress(status.and_then(|job| job.progress.as_deref()))
                .map_or((0, None), |(completed, total)| (completed, Some(total)));
            body = body.child(feedback::long_task(
                if status.is_some_and(|job| job.status == "running") {
                    self.snapshot.i18n.text("native.b3.generatingSummary")
                } else {
                    self.snapshot.i18n.text("native.b3.summaryQueued")
                },
                self.ai
                    .observed_at
                    .map_or(Duration::ZERO, |start| start.elapsed()),
                feedback::TaskProgress::new(completed, total),
                self.button(
                    "ai-cancel",
                    self.text("取消生成", "Cancel generation"),
                    false,
                    self.writable(),
                    Self::cancel_summary,
                    cx,
                )
                .into_any_element(),
                t,
            ));
        } else if self
            .ai
            .job
            .as_ref()
            .is_some_and(|job| job.status == "failed")
        {
            body = body.child(view_state::failure(
                self.snapshot
                    .i18n
                    .text("native.b3.couldntGenerateTheSummary"),
                if self.ai.report.is_some() {
                    self.snapshot
                        .i18n
                        .text("native.b3.thePreviousSummaryIsStillAvailable")
                } else {
                    self.snapshot
                        .i18n
                        .text("native.b3.thereIsNoAvailableSummary")
                },
                [generate.into_any_element(), triage.into_any_element()],
                t,
            ));
        } else if self.ai.gate != Some(ModelGate::Ready) {
            let setting = if self.ai.gate == Some(ModelGate::Model) {
                "settings.ai.model-url"
            } else {
                "settings.ai.external-access"
            };
            let reason = match self.ai.gate {
                Some(ModelGate::Consent) => self
                    .snapshot
                    .i18n
                    .text("native.b3.allowExternalProcessingInAiSettingsFirst"),
                Some(ModelGate::Model) => self
                    .snapshot
                    .i18n
                    .text("native.b3.configureAnAvailableModelInAiSettingsFirst"),
                _ if self.idle() => self
                    .snapshot
                    .i18n
                    .text("native.b3.aiSettingsCouldntBeLoadedSummaryAndTriage"),
                _ => self.snapshot.i18n.text("native.b3.checkingAiSettings"),
            };
            body = body
                .child(feedback::inline(feedback::Tone::Warn, reason, t))
                .child(row().child(generate).child(triage).child(self.button(
                    "ai-open-settings",
                    self.snapshot.i18n.text("native.b3.openAiSettings"),
                    false,
                    self.idle(),
                    move |this, w, cx| this.open_tool_setting(setting, w, cx),
                    cx,
                )));
        } else {
            let state = self.list_state(self.ai.report.is_some());
            body = body
                .child(match state {
                    view_state::ListState::Empty => view_state::empty(
                        self.snapshot.i18n.text("native.b3.noInboxSummaryHere"),
                        self.snapshot
                            .i18n
                            .text("native.b3.generateASummaryOfUnreadMailFromThe"),
                        generate.into_any_element(),
                        t,
                    ),
                    view_state::ListState::Failed => self.list_failure(
                        self.snapshot.i18n.text("native.b3.couldntLoadTheSummary"),
                        self.snapshot
                            .i18n
                            .text("native.b3.thereIsNoAvailableCachedSummary"),
                        cx,
                    ),
                    _ => row().child(generate),
                })
                .child(triage.self_start())
                .children((!self.ai.triage_enabled).then(|| {
                    self.hint(
                        self.snapshot
                            .i18n
                            .text("native.b3.enableAutomaticSummariesToRunTriage"),
                    )
                }));
        }
        body.children(self.cached_read_failure(
            self.ai.report.is_some(),
            self.snapshot.i18n.text("native.b3.couldntLoadTheSummary"),
            cx,
        ))
        .children(
            self.ai
                .report
                .as_ref()
                .map(|report| self.render_summary_report(report, cx)),
        )
    }

    fn render_summary_report(&self, report: &SummaryReport, cx: &Context<Self>) -> Div {
        let references: HashMap<_, _> = report
            .meta
            .message_index
            .iter()
            .map(|reference| (reference.r#ref.as_str(), reference))
            .collect();
        let generated = Local
            .timestamp_opt(report.meta.generated_at_epoch, 0)
            .single()
            .map(|date| {
                format!(
                    "{} {}",
                    self.snapshot.i18n.date(date.date_naive()),
                    self.snapshot.i18n.time(date.time())
                )
            });
        self.card()
            .child(self.heading(report.title.clone()))
            .child(
                row()
                    .child(self.hint(if self.ai.fresh {
                        self.text("最新缓存", "Current cache")
                    } else {
                        self.text("较早缓存", "Older cache")
                    }))
                    .children(generated.map(|date| self.hint(date)))
                    .child(self.hint(format!(
                        "{} {} · {} {}",
                        self.text("纳入", "Included"),
                        report.meta.included,
                        self.text("缺正文", "Missing body"),
                        report.meta.skipped_no_body
                    )))
                    .children(
                        report
                            .meta
                            .truncated_any
                            .then(|| self.hint(self.text("输入已裁剪", "Input truncated"))),
                    )
                    .children(report.deid.as_deref().map(|mode| {
                        self.hint(if mode == "applied" {
                            self.text("已脱敏", "De-identified")
                        } else {
                            self.text("未脱敏", "De-identification off")
                        })
                    })),
            )
            .child(div().child(report.overview.clone()))
            .children(report.items.iter().enumerate().map(|(index, item)| {
                column()
                    .child(self.heading(item.title.clone()))
                    .child(div().child(item.detail.clone()))
                    .child(
                        row().children(item.refs.iter().enumerate().filter_map(|(i, key)| {
                            let reference = references.get(key.as_str())?;
                            let id = reference.message_id.clone();
                            let scope = ToolRowScope::single(ToolTarget::new(
                                ToolObject::SummaryMessage,
                                id.clone(),
                                Some(index.to_string()),
                            ));
                            let button = self
                                .button(
                                    format!("summary-message-{index}-{i}"),
                                    format!("{} · {}", key, reference.subject),
                                    false,
                                    self.idle(),
                                    move |this, w, cx| this.open_mail(id.clone(), w, cx),
                                    cx,
                                )
                                .max_w_full()
                                .overflow_hidden();
                            Some(row_target::anchor(
                                div().min_w_0().max_w_full().child(button),
                                &scope,
                            ))
                        })),
                    )
            }))
    }
}
