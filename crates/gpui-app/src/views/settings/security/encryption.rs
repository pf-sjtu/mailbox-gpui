//! 安全设置中的数据库实际格式、文件清单和新写入策略。
use super::{SettingsView, TaskKind, column, row};
use gpui_kit::{Context, Div, ParentElement, Window};
use mailbox_service::{
    dtos::{DatabaseEncryptionSetRequestDto, DatabaseEncryptionStatusDto},
    system::{database_encryption_set, database_encryption_status},
};

impl SettingsView {
    pub(super) fn read_encryption(&mut self, window: &Window, cx: &Context<Self>) {
        self.run(
            "encryption-load",
            TaskKind::Read,
            database_encryption_status(),
            window,
            cx,
            |this, status, _, _| this.form.security.encryption = Some(status),
        );
    }

    pub(super) fn encryption_controls(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(status) = &self.form.security.encryption else {
            return self.unavailable(
                "encryption-load",
                self.button(
                    "encryption-retry",
                    self.snapshot.i18n.text("settings.security.retry"),
                    false,
                    |this, w, cx| this.read_encryption(w, cx),
                    cx,
                ),
            );
        };
        let enabled = status.enabled;
        let mut controls = column()
            .children(encryption_details(self.snapshot.i18n, status).map(|line| self.hint(line)));
        if status.database_format != "absent"
            || status.plaintext_blobs > 0
            || status.encrypted_blobs > 0
        {
            controls = controls.child(
                self.hint(
                    self.snapshot
                        .i18n
                        .text("settings.security.offlineMigration"),
                ),
            );
        }
        if !status.sqlcipher_available {
            return controls.child(
                self.hint(
                    self.snapshot
                        .i18n
                        .text("settings.security.sqlcipherUnavailable"),
                ),
            );
        }
        let mut actions = row();
        if self.form.security.confirm {
            if !enabled {
                controls = controls.child(self.field(
                    "database-secret",
                    self.snapshot.i18n.text("settings.security.databaseSecret"),
                    true,
                    window,
                    cx,
                ));
            }
            actions = self.database_confirmation(enabled, cx);
        } else {
            actions = actions.child(self.button(
                "database-encryption-toggle",
                if enabled {
                    self.snapshot
                        .i18n
                        .text("settings.security.disableEncryption")
                } else {
                    self.snapshot
                        .i18n
                        .text("settings.security.enableEncryption")
                },
                false,
                |this, _, cx| {
                    this.form.security.confirm = true;
                    cx.notify();
                },
                cx,
            ));
        }
        controls.child(actions)
    }

    fn database_confirmation(&self, enabled: bool, cx: &Context<Self>) -> Div {
        row()
            .child(
                self.button(
                    "database-confirm",
                    self.snapshot
                        .i18n
                        .text("settings.security.confirmEncryption"),
                    true,
                    move |this, w, cx| {
                        let request = DatabaseEncryptionSetRequestDto {
                            enabled: !enabled,
                            passphrase: this.optional("database-secret", cx),
                        };
                        this.run(
                            "encryption-save",
                            TaskKind::Save,
                            database_encryption_set(request),
                            w,
                            cx,
                            |this, status, w, cx| {
                                this.form.security.confirm = false;
                                this.form.security.encryption = Some(status);
                                this.clear_field("database-secret", w, cx);
                            },
                        );
                    },
                    cx,
                ),
            )
            .child(self.button(
                "database-cancel",
                self.snapshot.i18n.text("settings.security.cancel"),
                false,
                |this, w, cx| {
                    if this.busy("encryption-save") {
                        return;
                    }
                    this.form.security.confirm = false;
                    this.clear_field("database-secret", w, cx);
                    cx.notify();
                },
                cx,
            ))
    }
}

pub(super) fn encryption_details(
    i18n: crate::i18n::I18n,
    status: &DatabaseEncryptionStatusDto,
) -> [String; 3] {
    let format = i18n.text(match status.database_format {
        "plaintext" => "settings.security.formatPlaintext",
        "sqlcipher" => "settings.security.formatSqlcipher",
        "absent" => "settings.security.formatAbsent",
        _ => "settings.security.formatUnknown",
    });
    [
        i18n.text("settings.security.currentDbFormat")
            .replace("{format}", format),
        i18n.text(if !status.enabled {
            "settings.security.policyOff"
        } else if status.encrypt_new_blobs {
            "settings.security.policyOn"
        } else {
            "settings.security.policyUnavailable"
        })
        .to_owned(),
        i18n.text("settings.security.blobInventory")
            .replace("{plaintext}", &status.plaintext_blobs.to_string())
            .replace("{encrypted}", &status.encrypted_blobs.to_string()),
    ]
}
