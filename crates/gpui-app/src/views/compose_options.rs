//! 撰写身份、模板和联系人建议。
mod picker;
use super::{
    icons::{IconName, icon},
    overlays::Overlay,
    shell::Shell,
    tr, ui,
};
use crate::theme::SPACING;
use gpui_kit::{
    Context, Div, Entity, ParentElement, Styled, Window, component::input::InputState, div,
    prelude::FluentBuilder as _, px, rgb,
};
use mailbox_service::{
    account::{identity_list, signature_list, template_list, template_render},
    contacts::recipient_autocomplete,
    dtos::{
        IdentityListRequestDto, RecipientAutocompleteRequestDto, SignatureListRequestDto,
        TemplateListRequestDto, TemplateRenderRequestDto,
    },
};

impl Shell {
    pub(super) fn compose_catalogs(&self, window: &Window, cx: &Context<Self>) {
        let Some(account_id) = self.composer.account.clone() else {
            return;
        };
        let session = self.composer.session;
        let target = account_id.clone();
        self.task(
            async move {
                tokio::join!(
                    identity_list(IdentityListRequestDto {
                        account_id: target.clone()
                    }),
                    signature_list(SignatureListRequestDto {
                        account_id: target.clone()
                    }),
                    template_list(TemplateListRequestDto { account_id: target })
                )
            },
            window,
            cx,
            move |this, (identities, signatures, templates), _, cx| {
                if this.composer.session != session
                    || this.composer.account.as_ref() != Some(&account_id)
                {
                    return;
                }
                let c = &mut this.composer;
                c.identities = identities.unwrap_or_default();
                c.signatures = signatures.unwrap_or_default();
                c.templates = templates.unwrap_or_default();
                if c.identity.is_none() {
                    c.identity = c
                        .identities
                        .iter()
                        .find(|row| row.is_default)
                        .or_else(|| c.identities.first())
                        .map(|row| row.identity_id.clone());
                }
                if c.signature.is_none() && c.origin.is_none() && c.draft.is_none() {
                    let bound = c
                        .identity
                        .as_deref()
                        .and_then(|id| c.identities.iter().find(|row| row.identity_id == id))
                        .and_then(|row| row.signature_id.as_deref())
                        .filter(|sig_id| c.signatures.iter().any(|s| s.signature_id == *sig_id))
                        .map(str::to_owned);
                    c.signature =
                        bound.or_else(|| c.signatures.first().map(|row| row.signature_id.clone()));
                }
                cx.notify();
            },
        );
    }

    pub(super) fn autocomplete(
        &self,
        field: Entity<InputState>,
        window: &Window,
        cx: &Context<Self>,
    ) {
        let Some(account_id) = self.composer.account.clone() else {
            return;
        };
        let current = field.read(cx).value();
        let query = current
            .rsplit([',', ';'])
            .next()
            .unwrap_or_default()
            .trim()
            .to_owned();
        if query.chars().count() < 2 {
            return;
        }
        let session = self.composer.session;
        self.join(
            self.service.blocking(move || {
                recipient_autocomplete(RecipientAutocompleteRequestDto {
                    account_id,
                    query,
                    limit: Some(6),
                })
            }),
            window,
            cx,
            move |this, result, _, cx| {
                if this.composer.session == session && field.read(cx).value() == current {
                    this.composer.suggestions = result
                        .unwrap_or_default()
                        .into_iter()
                        .map(|entry| entry.address)
                        .collect();
                    this.composer.suggestion_field = Some(field);
                    cx.notify();
                }
            },
        );
    }

    #[allow(clippy::too_many_lines, reason = "同一视图的层级与交互按阅读顺序声明")]
    pub(super) fn compose_options(&self, cx: &Context<Self>) -> Div {
        let c = &self.composer;
        let blocked = c.saving || c.sending;
        let accounts = self
            .state
            .accounts
            .iter()
            .filter(|a| !a.policy_read_only && !a.receive_only)
            .map(|a| (a.account_id.clone(), a.email.clone()))
            .collect::<Vec<_>>();
        let identities = c
            .identities
            .iter()
            .map(|a| {
                (
                    a.identity_id.clone(),
                    if a.display_name.is_empty() {
                        a.reply_to_address.clone().unwrap_or_else(|| {
                            self.i18n.text("native.ui.defaultIdentity").to_owned()
                        })
                    } else {
                        a.display_name.clone()
                    },
                )
            })
            .collect::<Vec<_>>();
        let signatures = std::iter::once((String::new(), tr(self.i18n, "无", "None").to_owned()))
            .chain(
                c.signatures
                    .iter()
                    .map(|row| (row.signature_id.clone(), row.name.clone())),
            )
            .collect::<Vec<_>>();
        let templates = c
            .templates
            .iter()
            .map(|row| (row.template_id.clone(), row.name.clone()))
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(self.compose_picker(
                ("compose-account", self.i18n.text("native.ui.sendFrom")),
                accounts,
                c.account.as_deref(),
                blocked || c.draft.is_some(),
                Self::select_compose_account,
                cx,
            ))
            .when(!identities.is_empty(), |row| {
                row.child(self.compose_picker(
                    ("compose-identity", self.i18n.text("native.ui.identity")),
                    identities,
                    c.identity.as_deref(),
                    blocked,
                    |this, id, w, cx| {
                        this.composer.identity = Some(id);
                        this.compose_changed(w, cx);
                    },
                    cx,
                ))
            })
            .when(!c.signatures.is_empty(), |row| {
                row.child(self.compose_picker(
                    ("compose-signature", self.i18n.text("native.ui.signature")),
                    signatures,
                    Some(c.signature.as_deref().unwrap_or("")),
                    blocked,
                    |this, id, w, cx| {
                        this.composer.signature = (!id.is_empty()).then_some(id);
                        this.compose_changed(w, cx);
                    },
                    cx,
                ))
            })
            .when(c.account.is_some(), |row| {
                row.child(
                    self.button(
                        "compose-signature-settings",
                        tr(
                            self.i18n,
                            "管理发信身份与签名",
                            "Manage sender identity and signature",
                        ),
                        false,
                        Self::open_compose_identity_setting,
                        cx,
                    )
                    .self_start(),
                )
            })
            .when(!c.templates.is_empty(), |row| {
                row.child(self.compose_picker(
                    ("compose-template", self.i18n.text("native.ui.template")),
                    templates,
                    None,
                    blocked,
                    Self::confirm_template,
                    cx,
                ))
            })
            .children(c.account.as_ref().map(|account| {
                let account = account.clone();
                let identity = c.identity.clone();
                self.button(
                    "compose-sender-settings",
                    self.i18n.text("native.ui.senderSettings"),
                    false,
                    move |this, w, cx| {
                        this.open_scoped_setting(
                            "settings.accounts.identity",
                            Some(account.clone()),
                            identity.clone(),
                            w,
                            cx,
                        );
                    },
                    cx,
                )
                .self_start()
            }))
    }

    fn select_compose_account(&mut self, id: String, w: &mut Window, cx: &mut Context<Self>) {
        if self.composer.draft.is_some() || self.composer.account.as_ref() == Some(&id) {
            return;
        }
        self.composer.account = Some(id);
        self.composer.identity = None;
        self.composer.signature = None;
        self.composer.identities.clear();
        self.composer.signatures.clear();
        self.composer.templates.clear();
        self.compose_catalogs(w, cx);
        self.compose_changed(w, cx);
    }

    fn confirm_template(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.composer.saving || self.composer.sending {
            return;
        }
        if self.composer.body.read(cx).value().is_empty()
            && self.composer.subject.read(cx).value().is_empty()
        {
            self.apply_template(id, window, cx);
        } else {
            self.show_overlay(Overlay::ReplaceTemplate(id), window, cx);
        }
    }

    pub(super) fn apply_template(&self, id: String, window: &Window, cx: &Context<Self>) {
        let (session, revision) = (self.composer.session, self.composer.revision);
        self.task(
            template_render(TemplateRenderRequestDto {
                template_id: id,
                variables: std::collections::HashMap::new(),
            }),
            window,
            cx,
            move |this, result, window, cx| {
                if this.composer.session != session || this.composer.revision != revision {
                    return;
                }
                match result {
                    Ok(template) => {
                        this.composer
                            .subject
                            .update(cx, |i, cx| i.set_value(template.subject, window, cx));
                        this.composer
                            .body
                            .update(cx, |i, cx| i.set_value(template.text_body, window, cx));
                        this.composer.signature = None;
                        this.compose_changed(window, cx);
                    }
                    Err(error) => this.report(error, cx),
                }
            },
        );
    }

    pub(super) fn compose_suggestions(&self, cx: &Context<Self>) -> Div {
        let c = &self.composer;
        let own_domain = c
            .account
            .as_ref()
            .and_then(|id| {
                self.state
                    .accounts
                    .iter()
                    .find(|account| &account.account_id == id)
            })
            .and_then(|a| a.email.rsplit_once('@').map(|(_, domain)| domain));
        let external = [&c.to, &c.cc, &c.bcc].iter().any(|field| {
            field
                .read(cx)
                .value()
                .split([',', ';'])
                .filter_map(|text| text.rsplit_once('@'))
                .any(|(_, domain)| {
                    own_domain.is_some_and(|own| !own.eq_ignore_ascii_case(domain.trim()))
                })
        });
        div()
            .flex()
            .flex_wrap()
            .gap(px(SPACING[1]))
            .when(external, |row| {
                let t = self.theme;
                row.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .rounded(px(6.))
                        .bg(rgb(t.secondary))
                        .pl(px(8.))
                        .child(icon(IconName::ShieldAlert, 14., t.warning))
                        .child(ui::badge(
                            self.i18n.text("native.ui.externalRecipients"),
                            t.warning,
                            t,
                        )),
                )
            })
            .children(c.suggestions.iter().enumerate().map(|(index, entry)| {
                let value = entry.clone();
                self.button(
                    ("recipient-suggestion", index),
                    entry.clone(),
                    false,
                    move |this, w, cx| {
                        if let Some(field) = this.composer.suggestion_field.take() {
                            let current = field.read(cx).value();
                            let prefix = current
                                .rfind([',', ';'])
                                .map_or("", |index| &current[..=index]);
                            field.update(cx, |i, cx| {
                                i.set_value(
                                    format!("{prefix} {value}, ").trim_start().to_owned(),
                                    w,
                                    cx,
                                );
                            });
                            this.compose_changed(w, cx);
                        }
                        this.composer.suggestions.clear();
                        cx.notify();
                    },
                    cx,
                )
            }))
    }
}
