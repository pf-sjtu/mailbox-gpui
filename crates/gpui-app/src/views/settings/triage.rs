use super::{
    SettingsView,
    widgets::{TaskKind, column, row},
};
use gpui_kit::{Context, Div, ParentElement, Window, prelude::FluentBuilder as _};
use mailbox_service::ai::triage::commands::{
    ai_triage_config_get, ai_triage_config_set, ai_triage_run_now, ai_triage_status,
};
use mailbox_service::dtos::AiTriageConfigDto;

impl SettingsView {
    pub(super) fn load_triage(&mut self, window: &Window, cx: &Context<Self>) {
        self.blocking(
            "triage-load",
            TaskKind::Read,
            ai_triage_config_get,
            window,
            cx,
            |this, state, w, cx| {
                for (id, value) in [
                    ("triage-days", state.scope_days.to_string()),
                    ("triage-body", state.body_concurrency.to_string()),
                    ("triage-llm", state.llm_concurrency.to_string()),
                    ("triage-threshold", state.cleanup_threshold.to_string()),
                ] {
                    this.set_field(id, value, w, cx);
                }
                this.form.ai.triage = Some(state);
            },
        );
        self.run(
            "triage-status",
            TaskKind::Read,
            ai_triage_status(),
            window,
            cx,
            |this, state, _, _| {
                this.form.ai.status = Some(state);
            },
        );
    }

    pub(super) fn triage_controls(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let Some(config) = &self.form.ai.triage else {
            return self.unavailable(
                "triage-load",
                self.button(
                    "triage-retry",
                    self.local("重试读取", "Retry loading"),
                    false,
                    |this, w, cx| this.load_triage(w, cx),
                    cx,
                ),
            );
        };
        let choices = self.triage_choices(config, cx);
        let paused = self.outbound_block();
        let mut body = column()
            .child(choices)
            .when_some(paused, |body, reason| {
                body.child(self.hint(format!(
                    "{} · {reason}",
                    self.local(
                        "自动摘要已保存但暂停",
                        "Saved automatic summaries are paused"
                    ),
                )))
            })
            .child(
                row()
                    .child(self.field(
                        "triage-days",
                        self.local("扫描范围（天）", "Scope (days)"),
                        false,
                        w,
                        cx,
                    ))
                    .child(self.field(
                        "triage-body",
                        self.local("正文并发", "Body concurrency"),
                        false,
                        w,
                        cx,
                    ))
                    .child(self.field(
                        "triage-llm",
                        self.local("模型并发", "Model concurrency"),
                        false,
                        w,
                        cx,
                    ))
                    .child(self.field(
                        "triage-threshold",
                        self.local("清理阈值", "Cleanup threshold"),
                        false,
                        w,
                        cx,
                    )),
            );
        body = body.child(self.triage_progress());
        body.child(
            row()
                .child(self.button(
                    "triage-save-btn",
                    self.local("保存分诊设置", "Save triage settings"),
                    true,
                    Self::save_triage,
                    cx,
                ))
                .child(self.feedback("triage-save"))
                .when(paused.is_none(), |row| {
                    row.child(self.button(
                        "triage-run-btn",
                        self.local("立即分诊", "Run triage"),
                        false,
                        |this, w, cx| {
                            this.run(
                                "triage-run",
                                TaskKind::Action,
                                ai_triage_run_now(),
                                w,
                                cx,
                                |_, (), _, _| {},
                            );
                        },
                        cx,
                    ))
                })
                .when_some(paused, |row, reason| {
                    row.child(self.hint(format!(
                        "{} · {reason}",
                        self.local("立即分诊暂停", "Run triage is paused")
                    )))
                })
                .child(self.feedback("triage-run")),
        )
    }

    fn triage_choices(&self, config: &AiTriageConfigDto, cx: &Context<Self>) -> Div {
        row()
            .child(self.toggle(
                "triage-auto-body",
                self.local("自动下载正文", "Download bodies automatically"),
                config.auto_download_enabled,
                |this, _, cx| {
                    if let Some(config) = &mut this.form.ai.triage {
                        config.auto_download_enabled = !config.auto_download_enabled;
                    }
                    cx.notify();
                },
                cx,
            ))
            .child(self.toggle(
                "triage-auto-summary",
                self.local("自动生成摘要", "Generate summaries automatically"),
                config.auto_summary_enabled,
                |this, _, cx| {
                    if let Some(config) = &mut this.form.ai.triage {
                        config.auto_summary_enabled = !config.auto_summary_enabled;
                    }
                    cx.notify();
                },
                cx,
            ))
    }

    pub(super) fn save_triage(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(mut config) = self.form.ai.triage.clone() else {
            return;
        };
        let Some(scope_days) = self.number("triage-days", "triage-save", cx) else {
            return;
        };
        let Some(body_concurrency) = self.number("triage-body", "triage-save", cx) else {
            return;
        };
        let Some(llm_concurrency) = self.number("triage-llm", "triage-save", cx) else {
            return;
        };
        let Some(cleanup_threshold) = self.number("triage-threshold", "triage-save", cx) else {
            return;
        };
        config.scope_days = scope_days;
        config.body_concurrency = body_concurrency;
        config.llm_concurrency = llm_concurrency;
        config.cleanup_threshold = cleanup_threshold;
        self.blocking(
            "triage-save",
            TaskKind::Save,
            move || ai_triage_config_set(config),
            w,
            cx,
            |this, saved, _, _| this.form.ai.triage = Some(saved),
        );
    }

    fn triage_progress(&self) -> Div {
        let mut body = column();
        if let Some(status) = &self.form.ai.status {
            body = body.child(self.hint(format!(
                "{} · {} {} · {} {} · {} {}",
                if status.running {
                    self.local("运行中", "Running")
                } else {
                    self.local("空闲", "Idle")
                },
                self.local("待下载", "Pending bodies"),
                status.pending_bodies,
                self.local("待摘要", "Pending summaries"),
                status.pending_summaries,
                self.local("失败", "Failures"),
                status.failed
            )));
        }
        body
    }
}
