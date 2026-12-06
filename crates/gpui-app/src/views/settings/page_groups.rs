use super::{
    SettingsView,
    widgets::{column, row},
};
use gpui_kit::{Context, Div, ParentElement, Window};

impl SettingsView {
    pub(super) fn privacy_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        column()
            .child(self.security_page(window, cx))
            .child(self.storage_section(window, cx))
            .child(self.deid_section(window, cx))
    }

    pub(super) fn advanced_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let agents = self.agents_page(window, cx);
        if !self.jobs.contains_key("startup-load") {
            self.load_autostart(window, cx);
        }
        if !self.jobs.contains_key("runtime") {
            self.load_runtime(window, cx);
        }
        self.poll_runtime(window, cx);
        column()
            .child(agents)
            .child(self.setting_card(
                "startup-save",
                self.local("Windows 开机启动", "Windows startup"),
                self.local(
                    "控制登录 Windows 后是否启动 Mailbox。",
                    "Choose whether Mailbox opens when you sign in to Windows.",
                ),
                self.startup_controls(cx),
            ))
            .child(self.setting_card(
                "runtime-card",
                self.local("后台运行状态", "Background activity"),
                "",
                self.runtime_controls(cx),
            ))
    }
    pub(super) fn scoped_account_page(
        &self,
        account: String,
        page: Div,
        cx: &Context<Self>,
    ) -> Div {
        let signature_account = account.clone();
        column()
            .child(
                row()
                    .child(self.button(
                        "account-signature-link",
                        self.local("发信身份与签名", "Sender identity and signature"),
                        false,
                        move |this, window, cx| {
                            let account = signature_account.clone();
                            this.with_shell(window, cx, move |shell, window, cx| {
                                shell.open_scoped_setting(
                                    "settings.accounts.identity",
                                    Some(account),
                                    None,
                                    window,
                                    cx,
                                );
                            });
                        },
                        cx,
                    ))
                    .child(self.button(
                        "account-alert-link",
                        self.local("该账户的提醒", "Alerts for this account"),
                        false,
                        move |this, window, cx| {
                            let account = account.clone();
                            this.with_shell(window, cx, move |shell, window, cx| {
                                shell.open_scoped_setting(
                                    "settings.mail.account-alerts",
                                    Some(account),
                                    None,
                                    window,
                                    cx,
                                );
                            });
                        },
                        cx,
                    )),
            )
            .child(page)
    }
}
