use super::{
    SettingsView,
    widgets::{TaskKind, column, command_error, row},
};
use gpui_kit::{Context, Div, ParentElement, Window};
use mailbox_service::{
    ai::deid::{
        DeidArchiveStatsDto, deid_archive_stats_get, deid_config_get, deid_config_set,
        deid_config_test,
    },
    dtos::{DeidConfigSetRequestDto, DeidConfigStatusDto, DeidConfigTestDto},
};

#[derive(Default)]
pub(super) struct Deid {
    config: Option<DeidConfigStatusDto>,
    pub(super) saved: Option<super::ai_status::RedactionStatus>,
    stats: Option<DeidArchiveStatsDto>,
    test: Option<DeidConfigTestDto>,
}

impl SettingsView {
    pub(super) fn read_deid(&mut self, w: &Window, cx: &Context<Self>) {
        self.run(
            "deid-load",
            TaskKind::Read,
            async { deid_config_get().await.map_err(command_error) },
            w,
            cx,
            |this, config, w, cx| {
                this.set_field("deid-url", config.base_url.clone(), w, cx);
                this.set_field("deid-timeout", config.timeout_secs.to_string(), w, cx);
                this.form.deid.saved = Some(super::ai_status::RedactionStatus {
                    enabled: config.enabled,
                    reachable: config.reachable,
                });
                this.form.deid.config = Some(config);
            },
        );
    }

    fn read_deid_stats(&mut self, w: &Window, cx: &Context<Self>) {
        self.run(
            "deid-stats",
            TaskKind::Read,
            async { deid_archive_stats_get().await.map_err(command_error) },
            w,
            cx,
            |this, stats, _, _| this.form.deid.stats = Some(stats),
        );
    }

    pub(super) fn deid_section(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        if !self.jobs.contains_key("deid-load") {
            self.read_deid(w, cx);
        }
        if !self.jobs.contains_key("deid-stats") {
            self.read_deid_stats(w, cx);
        }
        let controls = self.deid_controls(w, cx);
        self.setting_card("deid-save", self.local("本地脱敏网关", "Local redaction gateway"),
            self.local("启用后，检测失败会阻止明文外发。网关地址仅限本机回环。",
                "When enabled, a detection failure blocks plaintext transfers. The gateway must use a loopback address."), controls)
    }

    fn deid_controls(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let Some(config) = &self.form.deid.config else {
            return self.unavailable(
                "deid-load",
                self.button(
                    "deid-retry",
                    self.local("重试读取", "Retry loading"),
                    false,
                    |this, w, cx| this.read_deid(w, cx),
                    cx,
                ),
            );
        };
        let mut details = column().child(
            row()
                .child(self.toggle(
                    "deid-toggle",
                    self.local("启用脱敏", "Enable redaction"),
                    config.enabled,
                    |this, _, cx| {
                        if let Some(config) = &mut this.form.deid.config {
                            config.enabled = !config.enabled;
                        }
                        cx.notify();
                    },
                    cx,
                ))
                .child(self.toggle(
                    "deid-degraded",
                    self.local("允许 CPU 降级", "Allow CPU fallback"),
                    config.allow_degraded,
                    |this, _, cx| {
                        if let Some(config) = &mut this.form.deid.config {
                            config.allow_degraded = !config.allow_degraded;
                        }
                        cx.notify();
                    },
                    cx,
                )),
        );
        let key = if config.has_token {
            self.local("Token（已存，留空保留）", "Token (saved, blank to keep)")
        } else {
            "Token"
        };
        details = details.child(self.deid_summary(config.reachable));
        details
            .child(
                row()
                    .child(self.field(
                        "deid-url",
                        self.local("本机网关 URL", "Loopback gateway URL"),
                        false,
                        w,
                        cx,
                    ))
                    .child(self.field(
                        "deid-timeout",
                        self.local("超时（秒）", "Timeout (seconds)"),
                        false,
                        w,
                        cx,
                    )),
            )
            .child(self.field("deid-token", key, true, w, cx))
            .child(
                row()
                    .child(self.button(
                        "save-deid",
                        self.local("保存网关", "Save gateway"),
                        true,
                        |this, w, cx| this.submit_deid(false, w, cx),
                        cx,
                    ))
                    .child(self.feedback("deid-save"))
                    .child(self.button(
                        "test-deid",
                        self.local("健康检查与预热", "Check health and warm up"),
                        false,
                        |this, w, cx| this.submit_deid(true, w, cx),
                        cx,
                    ))
                    .child(self.button(
                        "refresh-deid-stats",
                        self.local("刷新档案统计", "Refresh archive statistics"),
                        false,
                        |this, w, cx| this.read_deid_stats(w, cx),
                        cx,
                    ))
                    .child(self.feedback("deid-test"))
                    .child(self.feedback("deid-stats")),
            )
    }

    pub(super) fn submit_deid(&mut self, test: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy("deid-test") || self.busy("deid-save") {
            return;
        }
        let key = if test { "deid-test" } else { "deid-save" };
        let Some(config) = &self.form.deid.config else {
            return;
        };
        let (enabled, allow_degraded) = (config.enabled, config.allow_degraded);
        let Some(timeout_secs) = self.number("deid-timeout", key, cx) else {
            return;
        };
        let request = DeidConfigSetRequestDto {
            enabled,
            base_url: self.optional("deid-url", cx),
            timeout_secs: Some(timeout_secs),
            categories: None,
            min_score: None,
            allow_degraded: Some(allow_degraded),
            token: self.optional("deid-token", cx),
            clear_token: None,
        };
        if test {
            self.form.deid.test = None;
            self.run(
                key,
                TaskKind::Action,
                async move { deid_config_test(Some(request)).await.map_err(command_error) },
                w,
                cx,
                |this, result, _, cx| {
                    if !result.ok && !result.warming_up {
                        this.fail(key, this.local("网关探测失败", "Gateway probe failed"), cx);
                    }
                    this.form.deid.test = Some(result);
                },
            );
        } else {
            self.run(
                key,
                TaskKind::Save,
                async move { deid_config_set(request).await.map_err(command_error) },
                w,
                cx,
                |this, config, w, cx| {
                    this.form.deid.saved = Some(super::ai_status::RedactionStatus {
                        enabled: config.enabled,
                        reachable: config.reachable,
                    });
                    this.form.deid.config = Some(config);
                    this.clear_field("deid-token", w, cx);
                },
            );
        }
    }

    fn deid_summary(&self, reachable: Option<bool>) -> Div {
        let mut details = column();
        if let Some(reachable) = reachable {
            details = details.child(self.hint(if reachable {
                self.local("网关在线", "Gateway reachable")
            } else {
                self.local("网关暂不可用", "Gateway unavailable")
            }));
        }
        if let Some(stats) = &self.form.deid.stats {
            details = details.child(self.hint(format!(
                "{} {} · {} {} · {} {}",
                self.local("实体", "Entities"),
                stats.stored.entity_count,
                self.local("档案", "Archives"),
                stats.stored.archive_count,
                self.local("本次运行复用", "Reused this run"),
                stats.reused_this_run
            )));
        }
        if let Some(test) = &self.form.deid.test {
            let status = if test.warming_up {
                self.local(
                    "网关正在预热，可稍后重试。",
                    "Gateway is warming up. Try again shortly.",
                )
            } else if test.ok {
                self.local("检查通过", "Gateway check passed")
            } else {
                self.local("检查失败", "Gateway check failed")
            };
            details = details.child(self.hint(format!(
                "{status} · {} {}",
                self.local("合成样本实体", "Synthetic entities"),
                test.detected_entities
            )));
        }
        details
    }
}
