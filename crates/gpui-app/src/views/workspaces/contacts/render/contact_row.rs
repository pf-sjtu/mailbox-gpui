//! 联系人列表行和详情。
use super::{WorkspacesView, primary_email};
use crate::{
    html_view::Mailto,
    views::workspaces::{
        row_target::{self, ToolObject, ToolRowScope, ToolTarget},
        widgets::{column, row},
    },
};
use gpui_kit::{Context, Div, ParentElement, StatefulInteractiveElement, Styled, Window, div};
use mailbox_service::dtos::ContactDto;

impl WorkspacesView {
    pub(super) fn render_contact(
        &self,
        contact: &ContactDto,
        writable: bool,
        wide: bool,
        cx: &Context<Self>,
    ) -> Div {
        let id = contact.contact_id.clone();
        let removed = contact.is_deleted;
        let expanded = self.contacts.detail.as_ref() == Some(&id);
        let target = ToolTarget::new(
            ToolObject::Contact,
            id.clone(),
            Some(contact.account_id.clone()),
        );
        let scope = ToolRowScope {
            trigger: target.clone(),
            selected: expanded.then_some(target).into_iter().collect(),
        };
        let detail = id.clone();
        let label = primary_email(contact).map(|email| email.address.clone());
        let display = if contact.display_name.trim().is_empty() {
            label.clone().unwrap_or_default()
        } else {
            contact.display_name.clone()
        };
        let address_hint = label
            .as_ref()
            .filter(|address| **address != display)
            .cloned();
        let menu = self.contact_menu_items(contact, writable, cx);
        let anchor = self.menu_row(
            row_target::anchor(self.card(), &scope),
            &scope,
            display.clone(),
            menu,
        );
        div().child(
            anchor
                .child(
                    row()
                        .child(self.heading(display).min_w_0().flex_1().truncate())
                        .children(contact.vip.then(|| self.hint("VIP"))),
                )
                .children(address_hint.map(|address| self.hint(address).truncate()))
                .child(
                    row()
                        .children(label.filter(|_| !removed).map(|address| {
                            let to = address.clone();
                            row()
                                .child(self.button(
                                    format!("contact-write-{id}"),
                                    self.snapshot.i18n.text("native.b3.writeEmail"),
                                    false,
                                    self.writable(),
                                    move |this, w, cx| this.write_contact(to.clone(), w, cx),
                                    cx,
                                ))
                                .child(self.button(
                                    format!("contact-copy-{id}"),
                                    self.text("复制地址", "Copy address"),
                                    false,
                                    self.idle(),
                                    move |this, _, cx| this.copy(address.clone(), cx),
                                    cx,
                                ))
                        }))
                        .children((!removed).then(|| {
                            self.button(
                                format!("contact-detail-{id}"),
                                self.snapshot.i18n.text("native.b3.details"),
                                false,
                                self.idle(),
                                move |this, _, cx| {
                                    this.contacts.detail = (this.contacts.detail.as_ref()
                                        != Some(&detail))
                                    .then(|| detail.clone());
                                    cx.notify();
                                },
                                cx,
                            )
                            .aria_expanded(expanded)
                        })),
                )
                .children(
                    ((expanded && !wide) || removed)
                        .then(|| self.contact_detail(contact, writable, cx)),
                ),
        )
    }

    pub(super) fn contact_detail(
        &self,
        contact: &ContactDto,
        writable: bool,
        cx: &Context<Self>,
    ) -> Div {
        let id = contact.contact_id.clone();
        let edit = id.clone();
        let vip = id.clone();
        let removed = contact.is_deleted;
        column()
            .children(contact.organization.clone().map(|text| div().child(text)))
            .child(
                row()
                    .children((!removed).then(|| {
                        self.button(
                            format!("contact-edit-{id}"),
                            self.text("编辑", "Edit"),
                            false,
                            writable,
                            move |this, w, cx| this.edit_contact(Some(&edit), w, cx),
                            cx,
                        )
                    }))
                    .children((!removed).then(|| {
                        self.button(
                            format!("contact-vip-{id}"),
                            if contact.vip {
                                self.text("取消 VIP", "Remove VIP")
                            } else {
                                self.text("标为 VIP", "Mark VIP")
                            },
                            false,
                            writable,
                            move |this, w, cx| this.toggle_vip(&vip, w, cx),
                            cx,
                        )
                    }))
                    .child(self.button(
                        format!("contact-remove-{id}"),
                        if removed {
                            self.text("恢复", "Restore")
                        } else {
                            self.text("删除", "Delete")
                        },
                        false,
                        writable,
                        move |this, w, cx| this.change_contact_deleted(id.clone(), removed, w, cx),
                        cx,
                    )),
            )
    }

    pub(super) fn write_contact(&self, address: String, w: &mut Window, cx: &mut Context<Self>) {
        let shell = self.shell.clone();
        w.defer(cx, move |w, cx| {
            let _ = shell.update(cx, |shell, cx| {
                shell.mailto(
                    Mailto {
                        to: vec![address],
                        ..Mailto::default()
                    },
                    w,
                    cx,
                );
            });
        });
    }
}
