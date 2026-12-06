use super::{
    SettingsView,
    widgets::{TaskKind, column, row},
};
use gpui_kit::{Context, Div, ParentElement, Window};
use mailbox_service::{
    ai::{llm_config_get, llm_config_set, llm_config_test},
    dtos::{AiTriageConfigDto, AiTriageStatusDto, LlmConfigSetRequestDto, LlmConfigStatusDto},
};

#[derive(Default)]
pub(super) struct Ai {
    llm: Option<LlmConfigStatusDto>,
    pub(super) saved_llm: Option<super::ai_status::ModelAccess>,
    pub(super) saved_consent: bool,
    pub(super) triage: Option<AiTriageConfigDto>,
    pub(super) status: Option<AiTriageStatusDto>,
}

impl SettingsView {
    fn load_llm(&mut self, window: &Window, cx: &Context<Self>) {
        self.blocking(
            "llm-load",
            TaskKind::Read,
            llm_config_get,
            window,
            cx,
            |this, state, w, cx| {
                for (id, value) in [
                    ("llm-url", state.base_url.clone().unwrap_or_default()),
                    ("llm-model", state.model.clone().unwrap_or_default()),
                    ("llm-max", state.max_tokens.to_string()),
                    ("llm-temp", state.temperature.clone()),
                    ("llm-timeout", state.timeout_secs.to_string()),
                    ("llm-chars", state.summarize_max_input_chars.to_string()),
                ] {
                    this.set_field(id, value, w, cx);
                }
                this.form.ai.saved_consent = state.privacy_notice_acknowledged;
                this.form.ai.saved_llm = Some((&state).into());
                this.form.ai.llm = Some(state);
            },
        );
    }

    pub(super) fn ai_page(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        if !self.jobs.contains_key("llm-load") {
            self.load_llm(w, cx);
        }
        if !self.jobs.contains_key("triage-load") {
            self.load_triage(w, cx);
        }
        let llm = self.llm_controls(w, cx);
        let triage = self.triage_controls(w, cx);
        let status = self.outbound_status(w, cx);
        let jev = self
            .expanded
            .contains("ai-jev")
            .then(|| self.jev_section(w, cx));
        column()
            .child(status)
            .child(self.setting_card(
                "llm-save",
                self.local("LLM 提供商", "LLM provider"),
                self.local(
                    "测试连接会向指定模型发送合成样本。",
                    "Connection tests send a synthetic sample to the configured model.",
                ),
                llm,
            ))
            .child(self.setting_card(
                "triage-save",
                self.local("自动分诊", "Automatic triage"),
                self.local(
                    "控制正文获取、模型摘要和清理候选范围。",
                    "Controls body downloads, summaries and cleanup candidate scope.",
                ),
                triage,
            ))
            .child(self.collapsible(
                "ai-jev",
                self.local("Jev 判别模型", "Jev decision model"),
                jev,
                cx,
            ))
    }

    fn llm_controls(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let Some(config) = &self.form.ai.llm else {
            return self.unavailable(
                "llm-load",
                self.button(
                    "llm-retry",
                    self.local("重试读取", "Retry loading"),
                    false,
                    |this, w, cx| this.load_llm(w, cx),
                    cx,
                ),
            );
        };
        let choices = self.llm_choices(config, cx);
        let key_label = if config.has_api_key {
            self.local(
                "API Key（已存，留空保留）",
                "API key (saved, blank to keep)",
            )
        } else {
            self.local("API Key", "API key")
        };
        let endpoints = row()
            .child(self.field("llm-url", self.local("服务地址", "Base URL"), false, w, cx))
            .child(self.field("llm-model", self.local("模型", "Model"), false, w, cx));
        let params = row()
            .child(self.field("llm-max", "Max tokens", false, w, cx))
            .child(self.field("llm-temp", "Temperature", false, w, cx))
            .child(self.field(
                "llm-timeout",
                self.local("超时（秒）", "Timeout (seconds)"),
                false,
                w,
                cx,
            ))
            .child(self.field(
                "llm-chars",
                self.local("摘要输入字符上限", "Summary input limit (characters)"),
                false,
                w,
                cx,
            ));
        column()
            .child(choices)
            .child(endpoints)
            .child(self.field("llm-key", key_label, true, w, cx))
            .child(self.collapsible(
                "ai-performance",
                self.local("性能参数", "Performance"),
                self.expanded.contains("ai-performance").then_some(params),
                cx,
            ))
            .child(
                row()
                    .child(self.button(
                        "llm-save-btn",
                        self.local("保存提供商", "Save provider"),
                        true,
                        |this, w, cx| this.submit_llm(false, w, cx),
                        cx,
                    ))
                    .child(self.feedback("llm-save"))
                    .child(self.button(
                        "llm-test-btn",
                        self.local("测试连接", "Test connection"),
                        false,
                        |this, w, cx| this.submit_llm(true, w, cx),
                        cx,
                    ))
                    .child(self.feedback("llm-test")),
            )
    }

    fn llm_choices(&self, config: &LlmConfigStatusDto, cx: &Context<Self>) -> Div {
        let enable = self.toggle(
            "llm-enabled",
            self.local("启用常规模型外发", "Enable general model external access"),
            config.enabled,
            |this, _, cx| {
                if let Some(config) = &mut this.form.ai.llm {
                    config.enabled = !config.enabled;
                }
                cx.notify();
            },
            cx,
        );
        let consent = if self.form.ai.saved_consent {
            self.button(
                "llm-consent",
                self.local(
                    "共享外发授权已确认 · 查看脱敏设置",
                    "Shared consent confirmed · View redaction settings",
                ),
                false,
                |this, window, cx| {
                    this.with_shell(window, cx, |shell, window, cx| {
                        shell.open_setting("settings.privacy.redaction", window, cx);
                    });
                },
                cx,
            )
        } else {
            self.toggle(
                "llm-consent",
                self.local(
                    "确认邮件数据外发授权",
                    "Acknowledge external access to mail data",
                ),
                config.privacy_notice_acknowledged,
                |this, _, cx| {
                    if let Some(config) = &mut this.form.ai.llm {
                        config.privacy_notice_acknowledged = !config.privacy_notice_acknowledged;
                    }
                    cx.notify();
                },
                cx,
            )
        };
        row().child(enable).child(consent)
    }

    pub(super) fn submit_llm(&mut self, test: bool, w: &mut Window, cx: &mut Context<Self>) {
        let key = if test { "llm-test" } else { "llm-save" };
        if !test && self.local_unsubscribe_running() {
            return self.fail(
                key,
                self.local(
                    "纯本地退订扫描进行中，完成后可保存 AI 设置。",
                    "A local-only unsubscribe scan is running. Save AI settings after it finishes.",
                ),
                cx,
            );
        }
        if self.busy("llm-save") || self.busy("llm-test") {
            return;
        }
        let Some(config) = &self.form.ai.llm else {
            return;
        };
        let enabled = config.enabled;
        let consent = config.privacy_notice_acknowledged;
        let Some(max_tokens) = self.number("llm-max", key, cx) else {
            return;
        };
        let Some(timeout_secs) = self.number("llm-timeout", key, cx) else {
            return;
        };
        let Some(summarize_max_input_chars) = self.number("llm-chars", key, cx) else {
            return;
        };
        let request = LlmConfigSetRequestDto {
            enabled,
            base_url: self.optional("llm-url", cx),
            model: self.optional("llm-model", cx),
            max_tokens,
            temperature: self.value("llm-temp", cx),
            timeout_secs,
            summarize_max_input_chars,
            api_key: self.optional("llm-key", cx),
            clear_api_key: None,
            test_connection: Some(false),
            acknowledge_privacy_notice: Some(consent),
        };
        if test {
            self.run(
                key,
                TaskKind::Action,
                async move {
                    let result = llm_config_test(request).await?;
                    if result.ok {
                        Ok(())
                    } else {
                        Err(result.message)
                    }
                },
                w,
                cx,
                |_, (), _, _| {},
            );
        } else {
            self.run(
                key,
                TaskKind::Save,
                llm_config_set(request),
                w,
                cx,
                |this, config, w, cx| {
                    this.form.ai.saved_consent = config.privacy_notice_acknowledged;
                    this.form.ai.saved_llm = Some((&config).into());
                    this.form.ai.llm = Some(config);
                    this.clear_field("llm-key", w, cx);
                },
            );
        }
    }
}
