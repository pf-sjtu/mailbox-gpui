use super::{
    SettingsView,
    widgets::{column, row},
};
use gpui_kit::{Context, Div, ParentElement, Window};

impl SettingsView {
    pub(super) fn wizard_config(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let identity = row()
            .child(self.field(
                "wizard-email",
                self.local("邮箱地址", "Email address"),
                false,
                window,
                cx,
            ))
            .child(self.field(
                "wizard-name",
                self.local("显示名", "Display name"),
                false,
                window,
                cx,
            ));
        let mut protocols = row();
        for (index, (value, label)) in [
            ("", self.local("自动", "Automatic")),
            ("imap", "IMAP / SMTP"),
            ("pop3", "POP3 / SMTP"),
            ("ews", "Exchange EWS"),
        ]
        .into_iter()
        .enumerate()
        {
            protocols = protocols.child(self.button(
                ("wizard-protocol", index),
                label,
                self.form.wizard.expected == value,
                move |this, _, cx| {
                    this.form.wizard.expected = value;
                    cx.notify();
                },
                cx,
            ));
        }
        let incoming = self.server_fields(true, window, cx);
        let outgoing = self.server_fields(false, window, cx);
        let mut auth = row();
        for (index, (value, label)) in [
            ("", self.local("使用建议认证", "Recommended authentication")),
            ("app_password", self.local("授权码", "App password")),
            ("password", self.local("密码", "Password")),
            ("oauth2", "OAuth 2.0"),
        ]
        .into_iter()
        .enumerate()
        {
            auth = auth.child(self.button(
                ("wizard-auth", index),
                label,
                self.form.wizard.auth == value,
                move |this, _, cx| {
                    this.form.wizard.auth = value;
                    cx.notify();
                },
                cx,
            ));
        }
        let mut body = column().child(identity).child(self.hint(self.local(
            "按邮箱发现 Gmail、Outlook、QQ、163、126 或自定义服务器。POP3 / EWS 须由服务发现。",
            "Discover Gmail, Outlook, QQ, 163, 126 or custom servers by address. POP3 and EWS require discovery.")))
            .child(protocols).child(incoming).child(outgoing).child(auth);
        if let Some(config) = &self.form.wizard.config {
            body = body
                .child(self.hint(format!(
                    "{} · {}:{} {} / {}:{} {}",
                    config.protocol.to_uppercase(),
                    config.incoming.host,
                    config.incoming.port,
                    config.incoming.security,
                    config.outgoing.host,
                    config.outgoing.port,
                    config.outgoing.security
                )))
                .child(self.hint(format!("{} · {}", config.source, config.auth_hint)));
        }
        body.child(
            row()
                .child(self.button(
                    "discover-account",
                    self.local("自动发现", "Discover servers"),
                    false,
                    |this, window, cx| this.wizard_discover(window, cx),
                    cx,
                ))
                .child(self.button(
                    "prepare-account",
                    self.local("下一步", "Continue"),
                    true,
                    |this, window, cx| this.wizard_prepare(window, cx),
                    cx,
                )),
        )
    }

    fn server_fields(
        &mut self,
        incoming: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (host, port, title, tls) = if incoming {
            (
                "incoming-host",
                "incoming-port",
                self.local("收信服务器", "Incoming server"),
                self.form.wizard.incoming_tls,
            )
        } else {
            (
                "outgoing-host",
                "outgoing-port",
                self.local("发信服务器", "Outgoing server"),
                self.form.wizard.outgoing_tls,
            )
        };
        let mut controls = row()
            .child(self.field(host, title, false, window, cx))
            .child(self.field(port, self.local("端口", "Port"), false, window, cx));
        for (index, (value, label)) in [
            ("", self.local("自动", "Auto")),
            ("ssl", "SSL/TLS"),
            ("starttls", "STARTTLS"),
        ]
        .into_iter()
        .enumerate()
        {
            controls = controls.child(self.button(
                (host, index),
                label,
                tls == value,
                move |this, _, cx| {
                    if incoming {
                        this.form.wizard.incoming_tls = value;
                    } else {
                        this.form.wizard.outgoing_tls = value;
                    }
                    cx.notify();
                },
                cx,
            ));
        }
        controls
    }
}
