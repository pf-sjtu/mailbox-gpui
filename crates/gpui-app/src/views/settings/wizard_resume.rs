use super::{AccountSummary, SettingsView, logic::protocol_id, widgets::TaskKind, wizard::Wizard};
use gpui_kit::{Context, Window};
use mailbox_service::{account::account_resolve_config, dtos::AccountConfigRequestDto};

impl SettingsView {
    pub(super) fn resume_prepared(
        &mut self,
        account: &AccountSummary,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let jobs = [
            "account-discover",
            "account-prepare",
            "account-validate",
            "oauth-start",
            "oauth-probe",
        ];
        if jobs.into_iter().any(|key| self.busy(key)) {
            return;
        }
        for key in jobs {
            self.jobs.remove(key);
        }
        let oauth = account.auth_type == "oauth2";
        let expected = match protocol_id(&account.protocol) {
            "pop3" => "pop3",
            "ews" => "ews",
            _ => "imap",
        };
        self.clear_wizard_fields(w, cx);
        let mut wizard = Wizard::default();
        wizard.account = Some(account.account_id.clone());
        wizard.expected = expected;
        wizard.auth = if oauth { "oauth2" } else { "password" };
        self.form.wizard = wizard;
        self.show_wizard();
        if oauth {
            let request = AccountConfigRequestDto {
                email: account.email.clone(),
                incoming_host: None,
                incoming_port: None,
                incoming_security: None,
                outgoing_host: None,
                outgoing_port: None,
                outgoing_security: None,
            };
            self.run(
                "account-discover",
                TaskKind::Read,
                account_resolve_config(request),
                w,
                cx,
                |this, config, _, _| this.set_resolved_config(config),
            );
        }
        cx.notify();
    }
}
