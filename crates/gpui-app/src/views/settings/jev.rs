use super::{
    SettingsView,
    widgets::{TaskKind, column, row},
};
use gpui_kit::{Context, Div, ParentElement, Window};
use mailbox_service::{
    ai::jev::commands::{jev_config_get, jev_config_set, jev_config_test},
    dtos::{JevConfigSetRequestDto, JevConfigStatusDto},
};

#[derive(Default)]
pub(super) struct Jev {
    config: Option<JevConfigStatusDto>,
    pub(super) saved_enabled: Option<bool>,
    result: Option<String>,
}

impl SettingsView {
    pub(super) fn read_jev(&mut self, w: &Window, cx: &Context<Self>) {
        self.blocking(
            "jev-load",
            TaskKind::Read,
            jev_config_get,
            w,
            cx,
            |this, config, w, cx| {
                for (id, value) in [
                    ("jev-url", config.base_url.clone()),
                    ("jev-model", config.model.clone()),
                    ("jev-protocol", config.protocol.clone()),
                    (
                        "jev-emulator",
                        config.emulation_model.clone().unwrap_or_default(),
                    ),
                    ("jev-timeout", config.timeout_secs.to_string()),
                    ("jev-chars", config.max_input_chars.to_string()),
                    ("jev-batch", config.batch_size.to_string()),
                    ("jev-concurrency", config.concurrency.to_string()),
                    ("jev-limit", config.max_per_round.to_string()),
                    ("jev-interval", config.sweep_interval_secs.to_string()),
                ] {
                    this.set_field(id, value, w, cx);
                }
                this.form.jev.saved_enabled = Some(config.enabled);
                this.form.jev.config = Some(config);
            },
        );
    }

    pub(super) fn jev_section(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        if !self.jobs.contains_key("jev-load") {
            self.read_jev(w, cx);
        }
        let controls = self.jev_controls(w, cx);
        self.setting_card(
            "jev-save",
            self.local("Jev 判别模型", "Jev classification model"),
            self.local(
                "用配置的模型判定邮件重要度。",
                "Classifies mail importance with the configured model.",
            ),
            controls,
        )
    }

    fn jev_controls(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let Some(config) = &self.form.jev.config else {
            return self.unavailable(
                "jev-load",
                self.button(
                    "jev-reload",
                    self.local("重试读取", "Retry loading"),
                    false,
                    |this, w, cx| this.read_jev(w, cx),
                    cx,
                ),
            );
        };
        let mut body = column().child(self.jev_toggles(config, cx));
        let key_hint = if config.has_api_key {
            self.local(
                "API Key（已存，留空保留）",
                "API key (saved, blank to keep)",
            )
        } else {
            "API key"
        };
        for fields in [
            [
                ("jev-url", self.local("服务地址", "Base URL")),
                ("jev-model", self.local("模型", "Model")),
                ("jev-protocol", self.local("协议", "Protocol")),
                ("jev-emulator", self.local("模拟模型", "Emulation model")),
            ],
            [
                ("jev-timeout", self.local("超时（秒）", "Timeout (seconds)")),
                ("jev-chars", self.local("字符上限", "Character limit")),
                ("jev-batch", self.local("批次大小", "Batch size")),
                ("jev-concurrency", self.local("并发", "Concurrency")),
            ],
        ] {
            let mut line = row();
            for (key, label) in fields {
                line = line.child(self.field(key, label, false, w, cx));
            }
            body = body.child(line);
        }
        if let Some(result) = &self.form.jev.result {
            body = body.child(self.hint(result.clone()));
        }
        body.child(
            row()
                .child(self.field(
                    "jev-limit",
                    self.local("每轮上限", "Round limit"),
                    false,
                    w,
                    cx,
                ))
                .child(self.field(
                    "jev-interval",
                    self.local("运行间隔（秒）", "Run interval (seconds)"),
                    false,
                    w,
                    cx,
                )),
        )
        .child(self.field("jev-key", key_hint, true, w, cx))
        .child(
            row()
                .child(self.button(
                    "jev-save-btn",
                    self.local("保存 Jev", "Save Jev"),
                    true,
                    |this, w, cx| this.submit_jev(false, w, cx),
                    cx,
                ))
                .child(self.feedback("jev-save"))
                .child(self.button(
                    "jev-test-btn",
                    self.local("测试判别模型", "Test classification"),
                    false,
                    |this, w, cx| this.submit_jev(true, w, cx),
                    cx,
                ))
                .child(self.feedback("jev-test")),
        )
    }

    pub(super) fn submit_jev(&mut self, test: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy("jev-save") || self.busy("jev-test") {
            return;
        }
        let key = if test { "jev-test" } else { "jev-save" };
        let Some(config) = &self.form.jev.config else {
            return;
        };
        let enabled = config.enabled;
        let Some(timeout_secs) = self.number("jev-timeout", key, cx) else {
            return;
        };
        let Some(max_input_chars) = self.number("jev-chars", key, cx) else {
            return;
        };
        let Some(batch_size) = self.number("jev-batch", key, cx) else {
            return;
        };
        let Some(concurrency) = self.number("jev-concurrency", key, cx) else {
            return;
        };
        let Some(max_per_round) = self.number("jev-limit", key, cx) else {
            return;
        };
        let Some(sweep_interval_secs) = self.number("jev-interval", key, cx) else {
            return;
        };
        let request = JevConfigSetRequestDto {
            enabled,
            protocol: self.value("jev-protocol", cx),
            base_url: self.value("jev-url", cx),
            model: self.value("jev-model", cx),
            emulation_model: self.optional("jev-emulator", cx),
            timeout_secs,
            max_input_chars,
            batch_size,
            concurrency,
            max_per_round,
            sweep_interval_secs,
            api_key: self.optional("jev-key", cx),
            clear_api_key: None,
            acknowledge_privacy_notice: None,
        };
        if test {
            self.form.jev.result = None;
            self.run(
                key,
                TaskKind::Action,
                async move {
                    let result = jev_config_test(request).await?;
                    if result.ok {
                        Ok(result.sample_level)
                    } else {
                        Err(result.error.unwrap_or_else(|| "JEV_TEST_FAILED".to_owned()))
                    }
                },
                w,
                cx,
                |this, level, _, _| {
                    this.form.jev.result = level.map(|level| {
                        format!(
                            "{} {level}",
                            this.local("合成样本分级", "Synthetic sample level")
                        )
                    });
                },
            );
        } else {
            self.run(
                key,
                TaskKind::Save,
                jev_config_set(request),
                w,
                cx,
                |this, config, w, cx| {
                    this.form.jev.saved_enabled = Some(config.enabled);
                    this.form.jev.config = Some(config);
                    this.clear_field("jev-key", w, cx);
                },
            );
        }
    }

    fn jev_toggles(&self, config: &JevConfigStatusDto, cx: &Context<Self>) -> Div {
        row()
            .child(self.toggle(
                "jev-enable",
                self.local("启用 Jev", "Enable Jev"),
                config.enabled,
                |this, _, cx| {
                    if let Some(config) = &mut this.form.jev.config {
                        config.enabled = !config.enabled;
                    }
                    cx.notify();
                },
                cx,
            ))
            .child(self.button(
                "jev-shared-consent",
                self.local("查看共享外发授权", "See shared external access"),
                false,
                |this, window, cx| {
                    this.with_shell(window, cx, |shell, window, cx| {
                        shell.open_setting("settings.ai.external-access", window, cx);
                    });
                },
                cx,
            ))
    }
}
