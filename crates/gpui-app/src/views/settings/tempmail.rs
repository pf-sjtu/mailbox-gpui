use super::{
    SettingsView,
    widgets::{TaskKind, column, row},
};
use gpui_kit::{Context, Div, ParentElement, Window};
use mailbox_service::{
    dtos::{
        TempMailConfigSetRequestDto, TempMailConfigStatusDto, TempMailSettingsDto,
        TempMailSettingsRequestDto,
    },
    tempmail::{
        temp_mail_global_inbox_set_enabled, temp_mail_settings, tempmail_config_set,
        tempmail_config_status,
    },
};

#[derive(Default)]
pub(super) struct TempMail {
    config: Option<TempMailConfigStatusDto>,
    probe: Option<TempMailSettingsDto>,
}

impl SettingsView {
    fn read_tempmail(&mut self, w: &Window, cx: &Context<Self>) {
        self.blocking(
            "tempmail-load",
            TaskKind::Read,
            tempmail_config_status,
            w,
            cx,
            |this, state, w, cx| {
                this.set_field(
                    "tempmail-worker",
                    state.worker_domain.clone().unwrap_or_default(),
                    w,
                    cx,
                );
                this.set_field(
                    "tempmail-domain",
                    state.email_domain.clone().unwrap_or_default(),
                    w,
                    cx,
                );
                this.form.tempmail.config = Some(state);
            },
        );
    }

    pub(super) fn tempmail_page(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        if !self.jobs.contains_key("tempmail-load") {
            self.read_tempmail(w, cx);
        }
        let controls = self.tempmail_controls(w, cx);
        let mut page = column().child(self.setting_card(
            "tempmail-save",
            self.local("服务端配置", "Server settings"),
            self.local(
                "Worker 提供可用域名，默认域用于新地址。",
                "The Worker provides available domains. New addresses use the default domain.",
            ),
            controls,
        ));
        if let Some(config) = &self.form.tempmail.config {
            let enabled = config.global_inbox_enabled;
            let inbox = row().child(self.toggle(
                "tempmail-global",
                self.local("全局管理收件箱", "Global management inbox"),
                enabled,
                move |this, w, cx| {
                    if this.busy("tempmail-save") {
                        return;
                    }
                    this.blocking(
                        "tempmail-global-save",
                        TaskKind::Save,
                        move || {
                            temp_mail_global_inbox_set_enabled(!enabled)
                                .map_err(super::widgets::command_error)
                        },
                        w,
                        cx,
                        |this, state, w, cx| {
                            this.form.tempmail.config = Some(state);
                            this.reload_shell(w, cx);
                        },
                    );
                },
                cx,
            ));
            page = page.child(self.setting_card("tempmail-global-save", self.local("管理权限", "Management access"),
                self.local("全局收件箱只供手动只读浏览，不提醒或归档到本机。",
                    "The global inbox is read-only and opened manually. It produces no alerts or local archives."), inbox));
        }
        page
    }

    fn tempmail_controls(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let Some(config) = &self.form.tempmail.config else {
            return self.unavailable(
                "tempmail-load",
                self.button(
                    "tempmail-load-btn",
                    self.local("重试读取", "Retry loading"),
                    false,
                    |this, w, cx| this.read_tempmail(w, cx),
                    cx,
                ),
            );
        };
        let label = if config.has_admin_password {
            self.local(
                "管理 Token（已存，留空保留）",
                "Admin token (saved, blank to keep)",
            )
        } else {
            self.local("管理 Token", "Admin token")
        };
        let mut body = column()
            .child(
                row()
                    .child(self.field(
                        "tempmail-worker",
                        self.local("Worker 域名", "Worker domain"),
                        false,
                        w,
                        cx,
                    ))
                    .child(self.field(
                        "tempmail-domain",
                        self.local("默认邮箱域名", "Default email domain"),
                        false,
                        w,
                        cx,
                    )),
            )
            .child(self.field("tempmail-secret", label, true, w, cx));
        if let Some(probe) = &self.form.tempmail.probe {
            body = body.child(self.hint(format!(
                "{} {} · {}",
                self.local("可用域名", "Available domains"),
                probe.domains.join(", "),
                probe.version.as_deref().unwrap_or("—")
            )));
        }
        body.child(
            row()
                .child(self.button(
                    "tempmail-save-btn",
                    self.local("保存设置", "Save settings"),
                    true,
                    Self::save_tempmail,
                    cx,
                ))
                .child(self.feedback("tempmail-save"))
                .child(self.button(
                    "tempmail-probe",
                    self.local("测试 Worker", "Test Worker"),
                    false,
                    |this, w, cx| {
                        let worker_base_url = this.optional("tempmail-worker", cx);
                        this.run(
                            "tempmail-test",
                            TaskKind::Action,
                            temp_mail_settings(TempMailSettingsRequestDto { worker_base_url }),
                            w,
                            cx,
                            |this, result, _, _| this.form.tempmail.probe = Some(result),
                        );
                    },
                    cx,
                ))
                .child(self.feedback("tempmail-test")),
        )
    }

    pub(super) fn save_tempmail(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy("tempmail-global-save") {
            return;
        }
        let (Some(worker_domain), Some(email_domain)) = (
            self.optional("tempmail-worker", cx),
            self.optional("tempmail-domain", cx),
        ) else {
            return self.fail(
                "tempmail-save",
                self.local("请输入两个域名", "Enter both domains"),
                cx,
            );
        };
        let request = TempMailConfigSetRequestDto {
            worker_domain,
            email_domain,
            admin_password: self.optional("tempmail-secret", cx),
            auto_grant_send: None,
            auto_grant_balance: None,
        };
        self.blocking(
            "tempmail-save",
            TaskKind::Save,
            move || tempmail_config_set(request),
            w,
            cx,
            |this, config, w, cx| {
                this.form.tempmail.config = Some(config);
                this.clear_field("tempmail-secret", w, cx);
                this.reload_shell(w, cx);
            },
        );
    }
}
