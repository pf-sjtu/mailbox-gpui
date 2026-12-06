//! 联系人、分组和 vCard 工具栏视图。

use gpui_kit::{
    Context, Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled,
};

use mailbox_service::dtos::ContactDto;

use super::{ContactTab, LIMIT, WorkspacesView, edit::primary_email};
use crate::views::{
    SettingsTab,
    ui::{self, view_state},
    workspaces::widgets::{column, row},
};

mod contact_row;
mod details;
mod menu;

impl WorkspacesView {
    #[expect(
        clippy::too_many_lines,
        reason = "视图按阅读顺序声明控件、状态和对应动作"
    )]
    pub(in crate::views::workspaces) fn render_contacts(
        &self,
        wide: bool,
        cx: &Context<Self>,
    ) -> Div {
        let contacts = &self.contacts;
        let writable = self
            .account(contacts.account.as_deref())
            .is_some_and(|a| self.account_write(&a.account_id));
        let page = contacts.offset / LIMIT + 1;
        let theme = self.snapshot.theme;
        let group = contacts.tab == ContactTab::Groups;
        let state = self.list_state(!contacts.rows.is_empty());
        let new_contact = || {
            self.button(
                "contact-new",
                self.text("新建联系人", "New contact"),
                true,
                writable,
                |this, w, cx| this.edit_contact(None, w, cx),
                cx,
            )
        };
        let empty_can_create = state == view_state::ListState::Empty
            && !contacts.deleted()
            && contacts.query.is_empty()
            && writable;
        let tabs = [
            (ContactTab::All, self.snapshot.i18n.text("contacts.title")),
            (
                ContactTab::Groups,
                self.snapshot.i18n.text("native.b3.groups"),
            ),
            (ContactTab::Deleted, self.text("已删除", "Deleted")),
        ];
        let controls = ui::segmented(theme)
            .id("contact-list-tabs")
            .role(gpui_kit::Role::RadioGroup)
            .aria_label(self.snapshot.i18n.text("native.b3.contactLists"))
            .children(tabs.into_iter().enumerate().map(|(index, (tab, title))| {
                self.on_control(
                    ui::state_control::radio_segment(
                        ("contact-tab", index),
                        title,
                        contacts.tab == tab,
                        theme,
                    )
                    .track_focus(&self.contact_focus[index]),
                    self.idle(),
                    move |this, w, cx| {
                        this.contacts.tab = tab;
                        this.contacts.detail = None;
                        this.contacts.offset = 0;
                        this.notice = None;
                        this.load_contacts(w, cx);
                    },
                    cx,
                )
            }));
        let header =
            column()
                .child(row().justify_between().child(controls).children(
                    (!group && !contacts.deleted() && !empty_can_create).then(new_contact),
                ))
                .child(self.account_controls(contacts.account.as_deref(), cx));
        if group {
            return header.child(self.contact_groups(cx));
        }
        let list = header
            .child(
                row()
                    .child(self.render_search(self.text("搜索联系人", "Search contacts"), cx))
                    .child(self.vcard_disclosure(cx)),
            )
            .children(
                contacts
                    .show_vcards
                    .then(|| self.contact_vcards(writable, cx)),
            )
            .children(self.cached_read_failure(
                state == view_state::ListState::Content,
                self.snapshot.i18n.text("native.b3.couldntLoadContacts"),
                cx,
            ))
            .children(match state {
                view_state::ListState::Content => None,
                view_state::ListState::Loading => {
                    Some(self.hint(self.snapshot.i18n.text("native.b3.loadingContacts")))
                }
                view_state::ListState::Failed => Some(
                    self.list_failure(
                        self.snapshot.i18n.text("native.b3.couldntLoadContacts"),
                        self.snapshot
                            .i18n
                            .text("native.b3.contactsForTheSelectedAccountAreUnavailable"),
                        cx,
                    ),
                ),
                view_state::ListState::Empty => Some(
                    self.empty_contacts(
                        empty_can_create
                            .then(new_contact)
                            .map(IntoElement::into_any_element),
                        cx,
                    ),
                ),
            })
            .children(
                contacts
                    .rows
                    .iter()
                    .map(|contact| self.render_contact(contact, writable, wide, cx)),
            )
            .children((page > 1 || contacts.more).then(|| {
                row()
                    .child(self.button(
                        "contact-prev",
                        self.text("上一页", "Previous"),
                        false,
                        page > 1 && self.idle(),
                        |this, w, cx| {
                            this.contacts.offset = this.contacts.offset.saturating_sub(LIMIT);
                            this.load_contacts(w, cx);
                        },
                        cx,
                    ))
                    .child(self.hint(format!("{page}")))
                    .child(self.button(
                        "contact-next",
                        self.text("下一页", "Next"),
                        false,
                        contacts.more && self.idle(),
                        |this, w, cx| {
                            this.contacts.offset = this.contacts.offset.saturating_add(LIMIT);
                            this.load_contacts(w, cx);
                        },
                        cx,
                    ))
            }));
        let detail = wide
            .then(|| {
                contacts
                    .rows
                    .iter()
                    .find(|contact| {
                        !contact.is_deleted && contacts.detail.as_ref() == Some(&contact.contact_id)
                    })
                    .map(|contact| {
                        self.card()
                            .child(self.heading(contact.display_name.clone()))
                            .children(
                                primary_email(contact)
                                    .map(|email| self.hint(email.address.clone())),
                            )
                            .child(self.contact_detail(contact, writable, cx))
                    })
            })
            .flatten();
        Self::tool_list_detail(list, detail)
    }

    fn vcard_disclosure(&self, cx: &Context<Self>) -> gpui_kit::Stateful<Div> {
        use gpui_kit::AccessibleAction;

        let expanded = self.contacts.show_vcards;
        let control = self
            .button(
                "contact-vcards",
                self.snapshot.i18n.text("native.b3.vcardImportAndExport"),
                false,
                self.idle(),
                |this, _, cx| this.set_vcards_expanded(!this.contacts.show_vcards, cx),
                cx,
            )
            .aria_expanded(expanded);
        if !self.idle() || self.snapshot.locked {
            return control;
        }
        [
            (AccessibleAction::Expand, true),
            (AccessibleAction::Collapse, false),
        ]
        .into_iter()
        .fold(
            control.track_focus(&self.contact_focus[3]),
            |control, (action, expanded)| {
                let view = cx.weak_entity();
                control.on_a11y_action(action, move |_, _, cx| {
                    let _ = view.update(cx, |this, cx| this.set_vcards_expanded(expanded, cx));
                })
            },
        )
    }

    fn set_vcards_expanded(&mut self, expanded: bool, cx: &mut Context<Self>) {
        if self.idle() && !self.snapshot.locked {
            self.contacts.show_vcards = expanded;
            cx.notify();
        }
    }

    fn empty_contacts(&self, new_contact: Option<gpui_kit::AnyElement>, cx: &Context<Self>) -> Div {
        let (reason, action) = if !self.contacts.query.is_empty() {
            (
                self.snapshot
                    .i18n
                    .text("native.b3.noContactsMatchYourSearch"),
                self.button(
                    "contact-clear-search",
                    self.snapshot.i18n.text("native.ui.clearSearch"),
                    false,
                    self.idle(),
                    |this, w, cx| {
                        this.clear_search_value(w, cx);
                        this.search_contacts(String::new(), w, cx);
                    },
                    cx,
                )
                .into_any_element(),
            )
        } else if self.contacts.deleted() {
            (
                self.snapshot
                    .i18n
                    .text("native.b3.thisAccountHasNoDeletedContacts"),
                self.button(
                    "contact-show-active",
                    self.snapshot.i18n.text("native.b3.showContacts"),
                    false,
                    self.idle(),
                    |this, w, cx| {
                        this.contacts.tab = ContactTab::All;
                        this.load_contacts(w, cx);
                    },
                    cx,
                )
                .into_any_element(),
            )
        } else if let Some(action) = new_contact {
            (
                self.snapshot
                    .i18n
                    .text("native.b3.noContactsHaveBeenAddedToThisAccount"),
                action,
            )
        } else {
            (
                self.snapshot
                    .i18n
                    .text("native.b3.selectAConnectedAccountThatAllowsEditing"),
                self.button(
                    "contact-accounts",
                    self.snapshot.i18n.text("native.b3.openAccountSettings"),
                    false,
                    self.idle(),
                    |this, w, cx| this.navigate_tool_setting(SettingsTab::Accounts, w, cx),
                    cx,
                )
                .into_any_element(),
            )
        };
        view_state::empty(
            self.snapshot.i18n.text("native.b3.noContactsHere"),
            reason,
            action,
            self.snapshot.theme,
        )
    }
}
