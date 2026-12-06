use super::{
    SettingsView,
    widgets::{TaskKind, column, row},
};
mod encryption;

use gpui_kit::{Context, Div, ParentElement, Window};
use mailbox_service::{
    dtos::{AppLockSetRequestDto, AppLockStatusDto, CryptoKeyDto, DatabaseEncryptionStatusDto},
    system::{app_lock_set, app_lock_status},
};

#[derive(Default)]
pub(super) struct Security {
    lock: Option<AppLockStatusDto>,
    encryption: Option<DatabaseEncryptionStatusDto>,
    confirm: bool,
    disable_lock: bool,
    pub(super) selected_account: Option<String>,
    pub(super) keys: Vec<CryptoKeyDto>,
}

impl SettingsView {
    fn read_lock(&mut self, window: &Window, cx: &Context<Self>) {
        self.blocking(
            "lock-load",
            TaskKind::Read,
            app_lock_status,
            window,
            cx,
            |this, status, window, cx| {
                this.set_field(
                    "lock-timeout",
                    status
                        .auto_lock_timeout_secs
                        .map_or_else(String::new, |n| n.to_string()),
                    window,
                    cx,
                );
                this.form.security.lock = Some(status);
            },
        );
    }

    pub(super) fn security_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if !self.jobs.contains_key("lock-load") {
            self.read_lock(window, cx);
        }
        if !self.jobs.contains_key("encryption-load") {
            self.read_encryption(window, cx);
        }
        if self.form.security.selected_account.is_none()
            && let Some(account) = self.snapshot.accounts.first()
        {
            self.read_keys(account.account_id.clone(), window, cx);
        }
        let lock = self.lock_controls(window, cx);
        let db = self.encryption_controls(window, cx);
        column()
            .child(self.setting_card(
                "lock-save",
                self.snapshot.i18n.text("settings.security.appLock"),
                self.snapshot.i18n.text("settings.security.lockStorage"),
                lock,
            ))
            .child(
                self.setting_card(
                    "encryption-save",
                    self.snapshot.i18n.text("settings.security.dbEncryption"),
                    self.snapshot
                        .i18n
                        .text("settings.security.encryptionPolicyDescription"),
                    db,
                ),
            )
            .child(self.setting_card(
                "key-trust-save",
                self.snapshot.i18n.text("settings.security.keys"),
                "",
                self.key_controls(cx),
            ))
    }

    fn lock_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let Some(status) = &self.form.security.lock else {
            return self.unavailable(
                "lock-load",
                self.button(
                    "lock-retry",
                    self.snapshot.i18n.text("settings.security.retry"),
                    false,
                    |this, w, cx| this.read_lock(w, cx),
                    cx,
                ),
            );
        };
        let enabled = status.enabled;
        let configured = status.passphrase_configured;
        if self.form.security.disable_lock && enabled {
            return self.disable_lock_controls(window, cx);
        }
        let password = self.field(
            "lock-secret",
            self.snapshot.i18n.text(if enabled && configured {
                "settings.security.newLockSecret"
            } else {
                "settings.security.setLockSecret"
            }),
            true,
            window,
            cx,
        );
        let timeout = self.field(
            "lock-timeout",
            self.snapshot.i18n.text("settings.security.timeout"),
            false,
            window,
            cx,
        );
        let mut actions = row()
            .child(self.button(
                "app-lock-save",
                if enabled {
                    self.snapshot.i18n.text("settings.security.saveLock")
                } else {
                    self.snapshot.i18n.text("settings.security.enableLock")
                },
                true,
                |this, w, cx| this.save_lock(true, w, cx),
                cx,
            ))
            .child(self.feedback("lock-save"));
        if enabled {
            actions = actions
                .child(self.button(
                    "app-lock-disable",
                    self.snapshot.i18n.text("settings.security.disableLock"),
                    false,
                    |this, w, cx| {
                        if !this.busy("lock-save") {
                            this.clear_field("lock-secret", w, cx);
                            this.form.security.disable_lock = true;
                            cx.notify();
                        }
                    },
                    cx,
                ))
                .child(self.button(
                    "app-lock-now",
                    self.snapshot.i18n.text("settings.security.lockNow"),
                    false,
                    |this, w, cx| {
                        this.with_shell(w, cx, super::Shell::trigger_lock_from_settings);
                    },
                    cx,
                ));
        }
        column()
            .child(self.hint(match (enabled, configured) {
                (true, _) => self.snapshot.i18n.text("settings.security.lockOn"),
                (false, true) => self.snapshot.i18n.text("settings.security.lockOffStored"),
                (false, false) => self.snapshot.i18n.text("settings.security.lockOff"),
            }))
            .child(row().child(password).child(timeout))
            .child(actions)
    }

    fn disable_lock_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        column()
            .child(
                self.field(
                    "lock-current-secret",
                    self.snapshot
                        .i18n
                        .text("settings.security.currentLockSecret"),
                    true,
                    window,
                    cx,
                ),
            )
            .child(
                row()
                    .child(self.button(
                        "app-lock-disable-confirm",
                        self.snapshot.i18n.text("settings.security.disableLock"),
                        true,
                        |this, w, cx| this.save_lock(false, w, cx),
                        cx,
                    ))
                    .child(self.button(
                        "app-lock-disable-cancel",
                        self.snapshot.i18n.text("settings.security.cancel"),
                        false,
                        |this, w, cx| {
                            if !this.busy("lock-save") {
                                this.form.security.disable_lock = false;
                                this.clear_field("lock-current-secret", w, cx);
                                this.jobs.remove("lock-save");
                                cx.notify();
                            }
                        },
                        cx,
                    )),
            )
    }

    pub(super) fn save_lock(&mut self, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy("lock-save") {
            return;
        }
        let auto_lock_timeout_secs = if enabled && self.optional("lock-timeout", cx).is_some() {
            let Some(seconds) = self.number("lock-timeout", "lock-save", cx) else {
                return;
            };
            Some(seconds)
        } else {
            None
        };
        let Some(status) = &self.form.security.lock else {
            return;
        };
        let field = lock_secret_field(enabled);
        let passphrase = self.value(field, cx);
        let request = match lock_request(status, enabled, passphrase, auto_lock_timeout_secs) {
            Ok(request) => request,
            Err(key) => return self.fail("lock-save", self.snapshot.i18n.text(key).to_owned(), cx),
        };
        self.clear_field(field, window, cx);
        self.blocking(
            "lock-save",
            TaskKind::Save,
            move || app_lock_set(request),
            window,
            cx,
            |this, status, window, cx| {
                this.set_field(
                    "lock-timeout",
                    status
                        .auto_lock_timeout_secs
                        .map_or_else(String::new, |n| n.to_string()),
                    window,
                    cx,
                );
                this.form.security.lock = Some(status);
                this.form.security.disable_lock = false;
                this.reload_shell(window, cx);
            },
        );
    }
}

fn lock_secret_field(enabled: bool) -> &'static str {
    if enabled {
        "lock-secret"
    } else {
        "lock-current-secret"
    }
}

fn lock_request(
    status: &AppLockStatusDto,
    enabled: bool,
    passphrase: String,
    auto_lock_timeout_secs: Option<u64>,
) -> Result<AppLockSetRequestDto, &'static str> {
    let passphrase = (!passphrase.is_empty()).then_some(passphrase);
    if passphrase.is_none() && !(enabled && status.enabled && status.passphrase_configured) {
        return Err(if enabled {
            "settings.security.setLockSecret"
        } else {
            "settings.security.currentLockSecret"
        });
    }
    Ok(AppLockSetRequestDto {
        enabled,
        passphrase,
        auto_lock_timeout_secs,
        max_failed_attempts: Some(status.max_failed_attempts),
    })
}

#[cfg(test)]
mod tests;
