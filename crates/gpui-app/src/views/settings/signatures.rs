#[cfg(feature = "ui-harness")]
mod harness_b5a;
mod persist;
use super::{
    SettingsView,
    widgets::{TaskKind, column, row},
};
use gpui_kit::{Context, Div, Focusable, ParentElement, Window, component::input::Textarea, px};
use mailbox_service::{
    account::{identity_list, signature_list},
    dtos::{IdentityDto, IdentityListRequestDto, SignatureDto, SignatureListRequestDto},
};

#[derive(Default)]
pub(super) struct Signatures {
    account: Option<String>,
    identities: Vec<IdentityDto>,
    catalog: Vec<SignatureDto>,
    identity: Option<usize>,
    editing: Option<usize>,
}

impl SettingsView {
    pub(super) fn select_scoped_signature(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.scoped_account.clone() else {
            return;
        };
        if self.form.signatures.account.as_ref() != Some(&account) {
            self.load_signatures(account, window, cx);
        } else if let Some(index) = self.scoped_identity.as_ref().and_then(|id| {
            self.form
                .signatures
                .identities
                .iter()
                .position(|entry| &entry.identity_id == id)
        }) {
            self.select_identity(Some(index), window, cx);
        }
    }

    fn load_signatures(&mut self, account_id: String, window: &Window, cx: &Context<Self>) {
        if self.busy("signature-save") || self.busy("signature-identity-save") {
            return;
        }
        self.jobs.remove("signatures-load");
        self.form.signatures = Signatures {
            account: Some(account_id.clone()),
            ..Signatures::default()
        };
        self.run(
            "signatures-load",
            TaskKind::Read,
            async move {
                let (identities, signatures) = tokio::join!(
                    identity_list(IdentityListRequestDto {
                        account_id: account_id.clone()
                    }),
                    signature_list(SignatureListRequestDto { account_id }),
                );
                Ok((identities?, signatures?))
            },
            window,
            cx,
            |this, (identities, signatures), window, cx| {
                let current = this
                    .scoped_identity
                    .as_ref()
                    .and_then(|id| identities.iter().position(|entry| &entry.identity_id == id))
                    .or_else(|| identities.iter().position(|entry| entry.is_default))
                    .or_else(|| (!identities.is_empty()).then_some(0));
                this.form.signatures.identities = identities;
                this.form.signatures.catalog = signatures;
                this.select_identity(current, window, cx);
            },
        );
    }

    fn select_identity(
        &mut self,
        identity: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.form.signatures.identity = identity;
        let selected = identity
            .and_then(|i| self.form.signatures.identities.get(i))
            .and_then(|entry| entry.signature_id.as_ref())
            .and_then(|id| {
                self.form
                    .signatures
                    .catalog
                    .iter()
                    .position(|entry| &entry.signature_id == id)
            });
        self.edit_signature(selected, window, cx);
    }

    pub(super) fn edit_signature(
        &mut self,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy("signature-save") || self.busy("signature-identity-save") {
            return;
        }
        self.form.signatures.editing = index;
        let entry = index.and_then(|index| self.form.signatures.catalog.get(index));
        let name = entry.map_or_else(String::new, |entry| entry.name.clone());
        let body = entry.map_or_else(String::new, |entry| entry.text_body.clone());
        self.set_field("signature-name", name, window, cx);
        self.signature_body
            .update(cx, |input, cx| input.set_value(body, window, cx));
        cx.notify();
    }

    pub(super) fn signatures_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if self.form.signatures.account.as_ref().is_some_and(|id| {
            !self
                .snapshot
                .accounts
                .iter()
                .any(|account| &account.account_id == id)
        }) {
            self.jobs.remove("signatures-load");
            self.form.signatures = Signatures::default();
            self.clear_field("signature-name", window, cx);
            self.signature_body
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        if self.form.signatures.account.is_none()
            && let Some(account) = self.snapshot.accounts.first()
        {
            self.load_signatures(account.account_id.clone(), window, cx);
        }
        let form = &self.form.signatures;
        let selected = form.account.as_ref();
        let mut body = column().child(
            row().children(
                self.snapshot
                    .accounts
                    .iter()
                    .enumerate()
                    .map(|(i, account)| {
                        let id = account.account_id.clone();
                        self.choice(
                            ("signature-account", i),
                            account.email.clone(),
                            selected == Some(&id),
                            move |this, window, cx| {
                                let id = id.clone();
                                this.change_signature_target(
                                    window,
                                    cx,
                                    move |this, window, cx| {
                                        this.load_signatures(id.clone(), window, cx);
                                    },
                                );
                            },
                            cx,
                        )
                    }),
            ),
        );
        if selected.is_none() {
            body =
                body.child(self.hint(self.local("请先添加邮箱账户", "Add a mail account first")));
        } else {
            body = body.child(self.feedback("signatures-load"));
        }
        if form.account.is_some()
            && matches!(
                self.jobs.get("signatures-load"),
                Some(super::widgets::Job::Done(_))
            )
        {
            body = body.child(self.signature_editor(window, cx));
        }
        self.setting_card(
            "signature-save",
            self.local("账户签名", "Account signatures"),
            self.local(
                "签名按发信身份自动附加。",
                "Automatic signatures follow the sending identity.",
            ),
            body,
        )
    }

    fn signature_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let form = &self.form.signatures;
        let (identities, signatures) = self.signature_choices(cx);
        let selected = form
            .editing
            .and_then(|index| form.catalog.get(index))
            .map(|entry| entry.signature_id.clone());
        let identity = form.identity.and_then(|index| form.identities.get(index));
        let can_attach = selected.is_some() && identity.is_some();
        let attached = identity.and_then(|entry| entry.signature_id.as_ref()) == selected.as_ref()
            && selected.is_some();
        let can_detach = identity.is_some_and(|entry| entry.signature_id.is_some());
        let can_default = identity.is_some_and(|entry| !entry.is_default);
        let name = self.field(
            "signature-name",
            self.local("签名名称", "Signature name"),
            false,
            window,
            cx,
        );
        let mut actions = row()
            .child(self.button(
                "signature-save-button",
                self.local("保存签名", "Save signature"),
                true,
                Self::save_signature,
                cx,
            ))
            .child(self.feedback("signature-save"));
        if can_attach && !attached {
            actions = actions.child(self.button(
                "signature-attach",
                self.local("设为此身份的默认签名", "Use as identity default"),
                false,
                move |this, w, cx| this.set_identity_signature(selected.clone(), false, w, cx),
                cx,
            ));
        }
        if can_detach {
            actions = actions.child(self.button(
                "signature-detach",
                self.local("关闭自动附加", "Disable automatic signature"),
                false,
                |this, w, cx| this.set_identity_signature(None, false, w, cx),
                cx,
            ));
        }
        if can_default {
            actions = actions.child(self.button(
                "identity-make-default",
                self.local("设为默认发信身份", "Make default identity"),
                false,
                |this, w, cx| this.set_identity_signature(None, true, w, cx),
                cx,
            ));
        }
        column()
            .child(identities)
            .child(signatures)
            .child(name)
            .child(
                self.anchor_input(
                    crate::views::ui::form_row::above(
                        self.local("签名正文", "Signature body"),
                        Textarea::new(&self.signature_body)
                            .h(px(136.))
                            .aria_label(self.local("签名正文", "Signature body")),
                        None,
                    ),
                    "signature-body",
                    self.signature_body.focus_handle(cx),
                    cx,
                ),
            )
            .child(actions)
            .child(self.feedback("signature-identity-save"))
    }

    fn signature_choices(&self, cx: &Context<Self>) -> (Div, Div) {
        let form = &self.form.signatures;
        let identities = row().children(form.identities.iter().enumerate().map(|(i, entry)| {
            let title = if entry.is_default {
                format!("{} · {}", entry.display_name, self.local("默认", "Default"))
            } else {
                entry.display_name.clone()
            };
            let choice = self.choice(
                ("signature-identity", i),
                title,
                form.identity == Some(i),
                move |this, window, cx| {
                    if !this.busy("signature-save") && !this.busy("signature-identity-save") {
                        this.change_signature_target(window, cx, move |this, window, cx| {
                            this.select_identity(Some(i), window, cx);
                        });
                    }
                },
                cx,
            );
            if form.identity == Some(i) {
                let anchor = if entry.is_default && self.target == Some("identity-make-default") {
                    "identity-make-default"
                } else {
                    "identity-name"
                };
                self.anchor_control(choice, anchor, cx)
            } else {
                choice
            }
        }));
        let signatures = row()
            .children(form.catalog.iter().enumerate().map(|(i, entry)| {
                self.choice(
                    ("signature-entry", i),
                    entry.name.clone(),
                    form.editing == Some(i),
                    move |this, window, cx| {
                        this.change_signature_target(window, cx, move |this, window, cx| {
                            this.edit_signature(Some(i), window, cx);
                        });
                    },
                    cx,
                )
            }))
            .child(self.button(
                "signature-new",
                self.local("新建签名", "New signature"),
                false,
                |this, window, cx| {
                    this.change_signature_target(window, cx, |this, window, cx| {
                        this.edit_signature(None, window, cx);
                    });
                },
                cx,
            ));
        (identities, signatures)
    }

    #[cfg(feature = "ui-harness")]
    pub(super) fn harness_current_identity(&self) -> Option<&str> {
        let form = &self.form.signatures;
        form.identities
            .get(form.identity?)
            .map(|row| row.identity_id.as_str())
    }

    pub(super) fn signature_dirty(&self, cx: &gpui_kit::App) -> bool {
        let form = &self.form.signatures;
        let saved = form.editing.and_then(|index| form.catalog.get(index));
        self.value("signature-name", cx).trim() != saved.map_or("", |entry| &entry.name)
            || self.signature_body.read(cx).value().as_ref()
                != saved.map_or("", |entry| &entry.text_body)
    }

    pub(super) fn reset_signature(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_signature(self.form.signatures.editing, window, cx);
    }
}
