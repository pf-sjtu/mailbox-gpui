use super::{
    SettingsView,
    logic::{host_port, protocol_id, valid_email},
    widgets::{TaskKind, column, row},
};
use gpui_kit::{Context, Div, ParentElement, Window};
use mailbox_service::{
    account::{account_prepare_add, account_resolve_config, account_validate_prepared},
    dtos::{
        AccountConfigRequestDto, AccountPrepareAddRequestDto, AccountResolvedConfigDto,
        AccountValidatePreparedRequestDto, OAuthBeginDto,
    },
};

#[derive(Default)]
pub(super) struct Wizard {
    pub(super) expected: &'static str,
    pub(super) incoming_tls: &'static str,
    pub(super) outgoing_tls: &'static str,
    pub(super) auth: &'static str,
    pub(super) config: Option<AccountResolvedConfigDto>,
    pub(super) account: Option<String>,
    pub(super) oauth: Option<OAuthBeginDto>,
    pub(super) oauth_connected: bool,
    pub(super) receipt: Option<String>,
    receive_only: bool,
}

impl SettingsView {
    pub(super) fn wizard_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut body = if let Some(receipt) = &self.form.wizard.receipt {
            column().child(receipt.clone())
        } else if self.form.wizard.account.is_some() {
            if self.form.wizard.auth == "oauth2" {
                self.oauth_page(window, cx)
            } else {
                self.password_fields(window, cx)
            }
        } else {
            self.wizard_config(window, cx)
        };
        body = body
            .child(self.feedback("account-discover"))
            .child(self.feedback("account-prepare"))
            .child(self.feedback("account-validate"))
            .child(row().child(self.button(
                "wizard-close",
                self.local("关闭向导", "Close setup"),
                false,
                |this, window, cx| {
                    if [
                        "account-discover",
                        "account-prepare",
                        "account-validate",
                        "oauth-start",
                        "oauth-probe",
                    ]
                    .into_iter()
                    .any(|key| this.busy(key))
                    {
                        return;
                    }
                    this.close_wizard();
                    this.clear_wizard_fields(window, cx);
                    this.form.wizard = Wizard::default();
                    cx.notify();
                },
                cx,
            )));
        let step = if self.form.wizard.receipt.is_some() {
            self.local("设置完成", "Setup complete")
        } else if self.form.wizard.account.is_some() {
            self.local("2 · 验证连接", "2 · Verify connection")
        } else {
            self.local("1 · 配置账户", "1 · Configure account")
        };
        self.setting_card("wizard", step, "", body)
    }

    fn wizard_request(&self, cx: &Context<Self>) -> Result<AccountConfigRequestDto, &'static str> {
        let email = self.value("wizard-email", cx).trim().to_owned();
        if !valid_email(&email) {
            return Err(self.local("请输入完整的邮箱地址", "Enter a complete email address"));
        }
        let invalid_server = self.local(
            "请成对输入服务器和有效端口",
            "Enter both a server and a valid port",
        );
        let incoming_host = self
            .optional("incoming-host", cx)
            .map(|host| host.trim().to_owned());
        let outgoing_host = self
            .optional("outgoing-host", cx)
            .map(|host| host.trim().to_owned());
        Ok(AccountConfigRequestDto {
            incoming_port: host_port(
                incoming_host.as_deref().unwrap_or(""),
                self.value("incoming-port", cx).trim(),
            )
            .map_err(|()| invalid_server)?,
            outgoing_port: host_port(
                outgoing_host.as_deref().unwrap_or(""),
                self.value("outgoing-port", cx).trim(),
            )
            .map_err(|()| invalid_server)?,
            email,
            incoming_host,
            outgoing_host,
            incoming_security: nonempty(self.form.wizard.incoming_tls),
            outgoing_security: nonempty(self.form.wizard.outgoing_tls),
        })
    }

    pub(super) fn wizard_discover(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.busy("account-prepare") || self.busy("account-discover") {
            return;
        }
        let request = match self.wizard_request(cx) {
            Ok(request) => request,
            Err(error) => return self.fail("account-discover", error, cx),
        };
        self.form.wizard.config = None;
        self.run(
            "account-discover",
            TaskKind::Read,
            account_resolve_config(request),
            window,
            cx,
            |this, config, _, _| this.form.wizard.config = Some(config),
        );
    }

    pub(super) fn wizard_prepare(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.busy("account-discover") || self.busy("account-prepare") {
            return;
        }
        let request = match self.wizard_request(cx) {
            Ok(request) => request,
            Err(error) => return self.fail("account-prepare", error, cx),
        };
        let display_name = self.optional("wizard-name", cx);
        let auth_type = nonempty(self.form.wizard.auth);
        let expected = self.form.wizard.expected;
        let mismatch = self.local("发现结果与所选协议不同，请检查服务器或改用自动。",
            "Discovered protocol differs from your selection. Check the servers or choose Automatic.");
        let oauth_unavailable = self.local(
            "当前服务只支持检测为 Google 或 Microsoft 的 OAuth。",
            "OAuth requires a detected Google or Microsoft provider.",
        );
        self.run(
            "account-prepare",
            TaskKind::Save,
            async move {
                let config = account_resolve_config(AccountConfigRequestDto {
                    email: request.email.clone(),
                    incoming_host: request.incoming_host.clone(),
                    incoming_port: request.incoming_port,
                    incoming_security: request.incoming_security.clone(),
                    outgoing_host: request.outgoing_host.clone(),
                    outgoing_port: request.outgoing_port,
                    outgoing_security: request.outgoing_security.clone(),
                })
                .await?;
                if !expected.is_empty() && protocol_id(&config.protocol) != expected {
                    return Err(mismatch.to_owned());
                }
                if auth_type.as_deref() == Some("oauth2") && config.oauth_provider.is_none() {
                    return Err(oauth_unavailable.to_owned());
                }
                let auth_type = auth_type.or_else(|| {
                    Some(
                        if config.oauth_provider.is_some() {
                            "oauth2"
                        } else {
                            "app_password"
                        }
                        .to_owned(),
                    )
                });
                account_prepare_add(AccountPrepareAddRequestDto {
                    email: request.email,
                    display_name,
                    auth_type,
                    incoming_host: request.incoming_host,
                    incoming_port: request.incoming_port,
                    incoming_security: request.incoming_security,
                    outgoing_host: request.outgoing_host,
                    outgoing_port: request.outgoing_port,
                    outgoing_security: request.outgoing_security,
                })
                .await
            },
            window,
            cx,
            |this, prepared, window, cx| {
                if this.form.wizard.auth.is_empty() {
                    this.form.wizard.auth = if prepared.config.oauth_provider.is_some() {
                        "oauth2"
                    } else {
                        "app_password"
                    };
                }
                this.form.wizard.account = Some(prepared.account_id);
                this.form.wizard.config = Some(prepared.config);
                this.accounts_changed(window, cx);
            },
        );
    }

    fn password_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut edit = column()
            .child(self.hint(self.local(
                "用户名留空时使用默认登录名。",
                "Leave the username empty to use the default login.",
            )))
            .child(
                row()
                    .child(self.field(
                        "wizard-user",
                        self.local("收信用户名", "Incoming username"),
                        false,
                        window,
                        cx,
                    ))
                    .child(self.field(
                        "wizard-secret",
                        self.local("收信密码或授权码", "Incoming password or app password"),
                        true,
                        window,
                        cx,
                    )),
            );
        let exchange = self
            .form
            .wizard
            .config
            .as_ref()
            .is_some_and(|config| protocol_id(&config.protocol) == "ews")
            || self.form.wizard.expected == "ews";
        if !exchange {
            edit = edit.child(row().child(self.toggle(
                "wizard-receive-only",
                self.local("仅收信", "Receive only"),
                self.form.wizard.receive_only,
                |this, _, cx| {
                    this.form.wizard.receive_only = !this.form.wizard.receive_only;
                    cx.notify();
                },
                cx,
            )));
            if !self.form.wizard.receive_only {
                edit = edit.child(
                    row()
                        .child(self.field(
                            "wizard-smtp-user",
                            self.local("发信用户名", "Outgoing username"),
                            false,
                            window,
                            cx,
                        ))
                        .child(self.field(
                            "wizard-smtp-secret",
                            self.local("发信凭据（留空同收信）", "Outgoing secret (optional)"),
                            true,
                            window,
                            cx,
                        )),
                );
            }
        }
        edit.child(row().child(self.button(
            "validate-account",
            self.local("验证并启用", "Verify and enable"),
            true,
            Self::wizard_validate,
            cx,
        )))
    }

    fn wizard_validate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy("account-validate") {
            return;
        }
        let Some(account_id) = self.form.wizard.account.clone() else {
            return;
        };
        let Some(imap_secret) = self.optional("wizard-secret", cx) else {
            return self.fail(
                "account-validate",
                self.local("请输入收信凭据", "Enter incoming credentials"),
                cx,
            );
        };
        let request = AccountValidatePreparedRequestDto {
            account_id,
            username: self.value("wizard-user", cx),
            imap_secret,
            smtp_username: self.optional("wizard-smtp-user", cx),
            smtp_secret: self.optional("wizard-smtp-secret", cx),
            validate_smtp: Some(!self.form.wizard.receive_only),
        };
        self.run(
            "account-validate",
            TaskKind::Save,
            account_validate_prepared(request),
            window,
            cx,
            |this, result, window, cx| {
                this.form.wizard.receipt = Some(this.probe_receipt(result.imap_ok, result.smtp_ok));
                this.clear_wizard_fields(window, cx);
                this.accounts_changed(window, cx);
            },
        );
    }

    pub(super) fn clear_wizard_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for key in [
            "wizard-email",
            "wizard-name",
            "wizard-user",
            "wizard-secret",
            "wizard-smtp-user",
            "wizard-smtp-secret",
            "wizard-oauth-code",
            "wizard-oauth-client",
            "incoming-host",
            "outgoing-host",
            "incoming-port",
            "outgoing-port",
        ] {
            self.clear_field(key, window, cx);
        }
        self.form.wizard.oauth = None;
    }

    pub(super) fn probe_receipt(&self, receive: bool, send: Option<bool>) -> String {
        let yes = self.local("通过", "Passed");
        let no = self.local("失败", "Failed");
        format!(
            "{} {} · {} {}",
            self.local("收信", "Incoming"),
            if receive { yes } else { no },
            self.local("发信", "Outgoing"),
            send.map_or(self.local("未测试", "Not tested"), |value| if value {
                yes
            } else {
                no
            })
        )
    }

    pub(super) fn set_resolved_config(&mut self, config: AccountResolvedConfigDto) {
        self.form.wizard.config = Some(config);
    }

    pub(super) fn oauth_provider(&self) -> Option<&str> {
        self.form.wizard.config.as_ref()?.oauth_provider.as_deref()
    }
}

fn nonempty(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| value.to_owned())
}

#[cfg(feature = "ui-harness")]
impl SettingsView {
    pub(in crate::views) fn contract_start_wizard(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use super::widgets::Job;

        self.show_wizard();
        self.wizard_discover(w, cx);
        assert!(
            matches!(self.jobs.get("account-discover"), Some(Job::Failed(error))
            if error == self.local("请输入完整的邮箱地址", "Enter a complete email address"))
        );
        for (id, value) in [
            ("wizard-email", "setup@fixture.invalid"),
            ("incoming-host", "imap.fixture.invalid"),
            ("incoming-port", "invalid"),
        ] {
            let _ = self.field(id, "", false, w, cx);
            self.fields[id].update(cx, |field, cx| field.set_value(value, w, cx));
        }
        self.wizard_discover(w, cx);
        assert!(
            matches!(self.jobs.get("account-discover"), Some(Job::Failed(error))
            if error == self.local("请成对输入服务器和有效端口", "Enter both a server and a valid port"))
        );
        self.fields["incoming-port"].update(cx, |field, cx| field.set_value("993", w, cx));
        self.wizard_discover(w, cx);
        assert!(self.busy("account-discover"));
    }

    pub(in crate::views) fn contract_discovery_failed(&self) -> bool {
        matches!(self.jobs.get("account-discover"), Some(super::widgets::Job::Failed(error))
            if error.contains("UI_HARNESS_NETWORK_DISABLED"))
            && self.form.wizard.config.is_none()
    }

    pub(in crate::views) fn contract_finish_wizard(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        assert_eq!(self.value("wizard-email", cx), "setup@fixture.invalid");
        self.wizard_prepare(w, cx);
        assert!(self.busy("account-prepare"));
    }

    pub(in crate::views) fn contract_prepare_failed(&self) -> bool {
        matches!(self.jobs.get("account-prepare"), Some(super::widgets::Job::Failed(error))
            if error.contains("UI_HARNESS_NETWORK_DISABLED"))
            && self.form.wizard.account.is_none()
    }
}
