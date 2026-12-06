use super::{
    SettingsView,
    logic::callback_code,
    widgets::{TaskKind, column, row},
};
use gpui_kit::{Context, Div, ParentElement, Window};
use mailbox_service::{
    account::{oauth_begin_auth, oauth_exchange_code},
    dtos::{OAuthBeginRequestDto, OAuthExchangeCodeRequestDto, OpenExternalUrlRequestDto},
    sync_commands::{AccountSyncRequestDto, account_revalidate},
    system::open_external_url,
};

impl SettingsView {
    pub(super) fn oauth_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if self.form.wizard.oauth_connected {
            return column()
                .child(self.hint(self.local(
                    "授权已保存，可重新验证连接。",
                    "Authorization is saved. You can retry the connection check.",
                )))
                .child(self.feedback("oauth-probe"))
                .child(row().child(self.button(
                    "oauth-verify",
                    self.local("重新验证连接", "Retry connection check"),
                    true,
                    Self::wizard_probe_oauth,
                    cx,
                )));
        }
        let provider = self.oauth_provider().unwrap_or("OAuth").to_owned();
        let mut body = column()
            .child(self.hint(format!("OAuth 2.0 · {provider}")))
            .child(self.field(
                "wizard-oauth-client",
                self.local("OAuth 客户端 ID（可选）", "OAuth client ID (optional)"),
                false,
                window,
                cx,
            ))
            .child(row().child(self.button(
                "oauth-begin",
                self.local("在浏览器中授权", "Authorize in browser"),
                true,
                Self::wizard_begin_oauth,
                cx,
            )))
            .child(self.feedback("oauth-start"));
        if self.form.wizard.oauth.is_some() {
            body = body.child(self.hint(self.local(
                "授权完成后粘贴完整回调地址。只收到授权码时也可粘贴授权码。",
                "Paste the full callback address after authorization. An authorization code can also be pasted.")))
                .child(self.field("wizard-oauth-code", self.local("回调地址或授权码", "Callback URL or authorization code"),
                    true, window, cx))
                .child(row().child(self.button("oauth-exchange", self.local("完成授权并验证", "Complete authorization and verify"),
                    true, Self::wizard_exchange_oauth, cx)));
        }
        body
    }

    fn wizard_begin_oauth(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy("account-validate") || self.busy("oauth-start") {
            return;
        }
        let Some(provider) = self.oauth_provider().map(str::to_owned) else {
            return;
        };
        if self.service.observe_only() {
            return;
        }
        let client_id = self.optional("wizard-oauth-client", cx);
        self.clear_field("wizard-oauth-code", window, cx);
        self.form.wizard.oauth = None;
        self.blocking(
            "oauth-start",
            TaskKind::Action,
            move || {
                let session = oauth_begin_auth(OAuthBeginRequestDto {
                    provider,
                    client_id,
                    redirect_port: 53682,
                })?;
                open_external_url(OpenExternalUrlRequestDto {
                    url: session.authorization_url.clone(),
                })?;
                Ok(session)
            },
            window,
            cx,
            |this, session, _, _| this.form.wizard.oauth = Some(session),
        );
    }

    fn wizard_exchange_oauth(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy("account-validate") || self.busy("oauth-start") {
            return;
        }
        let (Some(session), Some(account_id)) =
            (&self.form.wizard.oauth, self.form.wizard.account.clone())
        else {
            return;
        };
        let Ok(code) = callback_code(
            &self.value("wizard-oauth-code", cx),
            &session.redirect_url,
            &session.csrf_state,
        ) else {
            return self.fail(
                "account-validate",
                self.local(
                    "回调地址或授权状态不匹配",
                    "Callback address or state does not match",
                ),
                cx,
            );
        };
        let request = OAuthExchangeCodeRequestDto {
            account_id: account_id.clone(),
            provider: session.provider.clone(),
            client_id: Some(session.client_id.clone()),
            redirect_url: session.redirect_url.clone(),
            pkce_verifier: session.pkce_verifier.clone(),
            code,
        };
        self.run(
            "account-validate",
            TaskKind::Save,
            async move {
                let token = oauth_exchange_code(request).await?;
                if token.access_token_stored {
                    Ok(())
                } else {
                    Err("OAUTH_ACCESS_TOKEN_NOT_STORED".to_owned())
                }
            },
            window,
            cx,
            |this, (), window, cx| {
                this.form.wizard.oauth = None;
                this.form.wizard.oauth_connected = true;
                this.clear_field("wizard-oauth-code", window, cx);
                this.accounts_changed(window, cx);
                this.wizard_probe_oauth(window, cx);
            },
        );
    }

    fn wizard_probe_oauth(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account_id) = self.form.wizard.account.clone() else {
            return;
        };
        self.run(
            "oauth-probe",
            TaskKind::Action,
            account_revalidate(AccountSyncRequestDto {
                account_id,
                lookback_days: None,
                history_backfill: false,
                folder_id: None,
                folder_ids: None,
            }),
            window,
            cx,
            |this, result, window, cx| {
                if result.imap_ok {
                    this.form.wizard.receipt = Some(this.probe_receipt(true, None));
                    this.clear_wizard_fields(window, cx);
                } else {
                    let reason = result
                        .error
                        .unwrap_or_else(|| this.probe_receipt(false, None));
                    this.fail("oauth-probe", reason, cx);
                }
                this.accounts_changed(window, cx);
            },
        );
    }
}
