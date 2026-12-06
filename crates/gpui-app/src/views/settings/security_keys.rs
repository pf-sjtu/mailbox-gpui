use super::{
    SettingsView,
    widgets::{TaskKind, column, row},
};
use gpui_kit::{Context, Div, ParentElement, Window, div};
use mailbox_service::{
    crypto::{crypto_key_list, crypto_key_set_trust},
    dtos::{CryptoKeyListRequestDto, CryptoKeyTrustRequestDto},
};

impl SettingsView {
    pub(super) fn read_keys(&mut self, account_id: String, window: &Window, cx: &Context<Self>) {
        if self.busy("key-trust-save") {
            return;
        }
        self.jobs.remove("crypto-keys");
        self.form.security.selected_account = Some(account_id.clone());
        self.form.security.keys.clear();
        self.blocking(
            "crypto-keys",
            TaskKind::Read,
            move || crypto_key_list(CryptoKeyListRequestDto { account_id }),
            window,
            cx,
            |this, keys, _, _| this.form.security.keys = keys,
        );
    }

    pub(super) fn key_controls(&self, cx: &Context<Self>) -> Div {
        let mut controls =
            column()
                .child(
                    row().children(self.snapshot.accounts.iter().enumerate().map(
                        |(i, account)| {
                            let id = account.account_id.clone();
                            let choice = self.choice(
                                ("crypto-account", i),
                                account.email.clone(),
                                self.form.security.selected_account.as_ref() == Some(&id),
                                move |this, w, cx| this.read_keys(id.clone(), w, cx),
                                cx,
                            );
                            if i == 0 {
                                self.anchor_control(choice, "mail-keys", cx)
                            } else {
                                choice
                            }
                        },
                    )),
                )
                .child(self.feedback("crypto-keys"));
        if self.form.security.keys.is_empty()
            && matches!(
                self.jobs.get("crypto-keys"),
                Some(super::widgets::Job::Done(_))
            )
        {
            controls =
                controls.child(self.hint(self.snapshot.i18n.text("settings.security.noKeys")));
        }
        for (i, key) in self.form.security.keys.iter().enumerate() {
            let actions = row().children(
                [
                    (
                        "unverified",
                        self.snapshot.i18n.text("settings.security.unverified"),
                    ),
                    (
                        "trusted",
                        self.snapshot.i18n.text("settings.security.trusted"),
                    ),
                    (
                        "distrusted",
                        self.snapshot.i18n.text("settings.security.distrusted"),
                    ),
                ]
                .into_iter()
                .enumerate()
                .map(|(action, (level, title))| {
                    let key_id = key.key_id.clone();
                    self.choice(
                        ("crypto-trust", i * 3 + action),
                        title,
                        key.trust_level == level,
                        move |this, w, cx| {
                            if this.busy("crypto-keys") {
                                return;
                            }
                            let request = CryptoKeyTrustRequestDto {
                                key_id: key_id.clone(),
                                trust_level: level.to_owned(),
                            };
                            this.blocking(
                                "key-trust-save",
                                TaskKind::Save,
                                move || crypto_key_set_trust(request),
                                w,
                                cx,
                                move |this, (), w, cx| {
                                    if let Some(account) =
                                        this.form.security.selected_account.clone()
                                    {
                                        this.read_keys(account, w, cx);
                                    }
                                },
                            );
                        },
                        cx,
                    )
                }),
            );
            controls = controls.child(
                div()
                    .child(
                        key.display_name
                            .clone()
                            .unwrap_or_else(|| key.email.clone()),
                    )
                    .child(self.hint(format!("{} · {}", key.kind, key.fingerprint)))
                    .child(actions),
            );
        }
        controls
    }
}
