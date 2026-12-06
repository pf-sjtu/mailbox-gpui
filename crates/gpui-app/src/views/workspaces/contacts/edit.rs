//! 编辑、VIP、删除和恢复联系人。

use gpui_kit::{Context, Window};
use mailbox_service::{
    contacts::{contact_delete, contact_restore, contact_upsert},
    dtos::{
        ContactDto, ContactEmailDto, ContactIdRequestDto, ContactPhoneDto, ContactUpsertRequestDto,
    },
};

use super::WorkspacesView;
use crate::views::workspaces::widgets::{FieldSpec, optional};

impl WorkspacesView {
    pub(super) fn edit_contact(
        &mut self,
        id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(account_id) = self.contacts.account.clone() else {
            return;
        };
        let existing = id.and_then(|id| self.contacts.rows.iter().find(|c| c.contact_id == id));
        let name = existing.map_or("", |c| c.display_name.as_str());
        let email = existing
            .and_then(primary_email)
            .map_or("", |e| e.address.as_str());
        let organization = existing
            .and_then(|c| c.organization.as_deref())
            .unwrap_or_default();
        let notes = existing
            .and_then(|c| c.notes.as_deref())
            .unwrap_or_default();
        let id = id.map(str::to_owned);
        self.form(
            self.text("编辑联系人", "Edit contact"),
            "",
            self.text("保存", "Save"),
            vec![
                FieldSpec::line(self.text("显示名称", "Display name"), name),
                FieldSpec::line(self.text("主邮箱", "Primary email"), email),
                FieldSpec::line(self.text("组织", "Organization"), organization),
                FieldSpec::area(self.text("备注", "Notes"), notes),
            ],
            move |this, values, w, cx| {
                let Some(email) = optional(&values[1]).filter(|email| email.contains('@')) else {
                    this.tell(
                        this.text("请输入有效邮箱", "Enter a valid email address"),
                        true,
                        cx,
                    );
                    return;
                };
                let existing = id
                    .as_ref()
                    .and_then(|id| this.contacts.rows.iter().find(|c| c.contact_id == *id));
                if id.is_some() && existing.is_none() {
                    return;
                }
                let mut request = contact_request(account_id.clone(), existing);
                request.display_name = optional(&values[0]).unwrap_or_else(|| email.clone());
                request.organization = optional(&values[2]);
                request.notes = optional(&values[3]);
                if let Some(primary) = request.emails.iter_mut().find(|e| e.is_primary) {
                    primary.address = email;
                } else {
                    request.emails.push(ContactEmailDto {
                        email_id: None,
                        address: email,
                        kind: "other".to_owned(),
                        is_primary: true,
                    });
                }
                this.save_contact(request, w, cx);
            },
            window,
            cx,
        );
    }

    fn save_contact(
        &mut self,
        request: ContactUpsertRequestDto,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.account_write(&request.account_id) {
            return;
        }
        self.blocking(
            move || contact_upsert(request),
            |this, _, w, cx| {
                this.done(this.text("联系人已保存", "Contact saved"), w, cx);
                this.load_contacts(w, cx);
            },
            window,
            cx,
        );
    }

    pub(super) fn toggle_vip(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(contact) = self
            .contacts
            .rows
            .iter()
            .find(|contact| contact.contact_id == id)
        {
            let mut request = contact_request(contact.account_id.clone(), Some(contact));
            request.vip = Some(!contact.vip);
            self.save_contact(request, window, cx);
        }
    }

    pub(super) fn change_contact_deleted(
        &mut self,
        id: String,
        deleted: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(contact) = self.contacts.rows.iter().find(|c| c.contact_id == id) else {
            return;
        };
        if !self.account_write(&contact.account_id) {
            return;
        }
        let account = contact.account_id.clone();
        let undo_id = id.clone();
        if deleted {
            self.blocking(
                move || contact_restore(ContactIdRequestDto { contact_id: id }),
                move |this, _, w, cx| {
                    this.tell_undo(
                        this.text("联系人已恢复", "Contact restored"),
                        move |this, w, cx| {
                            if this.account_write(&account) {
                                let request = ContactIdRequestDto {
                                    contact_id: undo_id.clone(),
                                };
                                this.blocking(
                                    move || contact_delete(request),
                                    |this, (), w, cx| {
                                        this.tell(
                                            this.snapshot.i18n.text("native.b3.restoreUndone"),
                                            false,
                                            cx,
                                        );
                                        this.load_contacts(w, cx);
                                    },
                                    w,
                                    cx,
                                );
                            }
                        },
                        w,
                        cx,
                    );
                    this.load_contacts(w, cx);
                },
                window,
                cx,
            );
        } else {
            self.blocking(
                move || contact_delete(ContactIdRequestDto { contact_id: id }),
                move |this, (), w, cx| {
                    this.contacts.detail = None;
                    this.tell_undo(
                        this.snapshot.i18n.text("native.b3.contactMovedToDeleted"),
                        move |this, w, cx| {
                            if this.account_write(&account) {
                                let request = ContactIdRequestDto {
                                    contact_id: undo_id.clone(),
                                };
                                this.blocking(
                                    move || contact_restore(request),
                                    |this, _, w, cx| {
                                        this.tell(
                                            this.snapshot.i18n.text("native.b3.deletionUndone"),
                                            false,
                                            cx,
                                        );
                                        this.load_contacts(w, cx);
                                    },
                                    w,
                                    cx,
                                );
                            }
                        },
                        w,
                        cx,
                    );
                    this.load_contacts(w, cx);
                },
                window,
                cx,
            );
        }
    }
}

pub(super) fn primary_email(contact: &ContactDto) -> Option<&ContactEmailDto> {
    contact
        .emails
        .iter()
        .find(|e| e.is_primary)
        .or_else(|| contact.emails.first())
}

fn contact_request(account_id: String, contact: Option<&ContactDto>) -> ContactUpsertRequestDto {
    ContactUpsertRequestDto {
        account_id,
        contact_id: contact.map(|c| c.contact_id.clone()),
        display_name: contact.map_or_else(String::new, |c| c.display_name.clone()),
        family_name: contact.and_then(|c| c.family_name.clone()),
        given_name: contact.and_then(|c| c.given_name.clone()),
        sort_key: contact.map(|c| c.sort_key.clone()),
        source: contact.map(|c| c.source.clone()),
        organization: contact.and_then(|c| c.organization.clone()),
        title: contact.and_then(|c| c.title.clone()),
        notes: contact.and_then(|c| c.notes.clone()),
        vip: contact.map(|c| c.vip),
        emails: contact.map_or_else(Vec::new, |c| {
            c.emails
                .iter()
                .map(|email| ContactEmailDto {
                    email_id: email.email_id.clone(),
                    address: email.address.clone(),
                    kind: email.kind.clone(),
                    is_primary: email.is_primary,
                })
                .collect()
        }),
        phones: contact.map_or_else(Vec::new, |c| {
            c.phones
                .iter()
                .map(|phone| ContactPhoneDto {
                    phone_id: phone.phone_id.clone(),
                    number: phone.number.clone(),
                    kind: phone.kind.clone(),
                })
                .collect()
        }),
    }
}
