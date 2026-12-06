//! 联系人分组与 vCard 工具。
use super::{ContactTab, WorkspacesView};
use crate::views::{
    ui::view_state,
    workspaces::{
        row_target::{self, ToolObject, ToolRowScope, ToolTarget},
        widgets::{column, row},
    },
};
use gpui_kit::{Context, Div, IntoElement, ParentElement, StatefulInteractiveElement, Styled};

impl WorkspacesView {
    pub(super) fn contact_vcards(&self, writable: bool, cx: &Context<Self>) -> Div {
        row()
            .child(self.button(
                "contact-import",
                self.text("导入 vCard", "Import vCard"),
                false,
                writable,
                Self::import_vcard,
                cx,
            ))
            .child(self.button(
                "contact-export",
                self.text("导出本页 vCard 到剪贴板", "Copy page as vCard"),
                false,
                !self.contacts.rows.is_empty() && !self.contacts.deleted() && self.idle(),
                |this, w, cx| {
                    this.export_vcard(
                        this.contacts
                            .rows
                            .iter()
                            .map(|c| c.contact_id.clone())
                            .collect(),
                        w,
                        cx,
                    );
                },
                cx,
            ))
            .children((!self.contacts.import_undo.is_empty()).then(|| {
                self.button(
                    "contact-import-undo",
                    self.text("撤销导入", "Undo import"),
                    false,
                    writable,
                    Self::undo_vcard_import,
                    cx,
                )
            }))
            .children(
                self.contacts
                    .import_errors
                    .iter()
                    .map(|error| self.hint(error.clone())),
            )
    }

    pub(super) fn contact_groups(&self, cx: &Context<Self>) -> Div {
        match self.list_state(!self.contacts.groups.is_empty()) {
            view_state::ListState::Failed => {
                return self.list_failure(
                    self.snapshot
                        .i18n
                        .text("native.b3.couldntLoadContactGroups"),
                    self.snapshot
                        .i18n
                        .text("native.b3.groupsForTheSelectedAccountAreUnavailable"),
                    cx,
                );
            }
            view_state::ListState::Loading => {
                return self.hint(self.snapshot.i18n.text("native.b3.loadingGroups"));
            }
            view_state::ListState::Empty => {
                return view_state::empty(
                    self.snapshot.i18n.text("native.b3.noGroupsHere"),
                    self.snapshot
                        .i18n
                        .text("native.b3.thisAccountHasNoContactGroups"),
                    self.button(
                        "contact-view-list",
                        self.snapshot.i18n.text("native.b3.showContacts"),
                        false,
                        self.idle(),
                        |this, _, cx| {
                            this.contacts.tab = ContactTab::All;
                            cx.notify();
                        },
                        cx,
                    )
                    .into_any_element(),
                    self.snapshot.theme,
                );
            }
            view_state::ListState::Content => {}
        }
        self.card()
            .children(
                self.cached_read_failure(
                    true,
                    self.snapshot
                        .i18n
                        .text("native.b3.couldntLoadContactGroups"),
                    cx,
                ),
            )
            .children(self.contacts.groups.iter().map(|group| {
                let id = group.group_id.clone();
                let current = self
                    .contacts
                    .expanded
                    .as_ref()
                    .filter(|expanded| expanded.group_id == group.group_id);
                let target = ToolTarget::new(
                    ToolObject::ContactGroup,
                    id.clone(),
                    self.contacts.account.clone(),
                );
                let scope = ToolRowScope {
                    trigger: target.clone(),
                    selected: current.is_some().then_some(target).into_iter().collect(),
                };
                row_target::anchor(column(), &scope)
                    .child(
                        self.button(
                            format!("contact-group-{}", id.clone()),
                            group.name.clone(),
                            false,
                            self.idle(),
                            move |this, w, cx| this.expand_group(id.clone(), w, cx),
                            cx,
                        )
                        .aria_expanded(current.is_some())
                        .self_start(),
                    )
                    .children(current.map(|expanded| {
                        column()
                            .children(expanded.recipients.is_empty().then(|| {
                                self.hint(self.text("没有可用成员", "No available members"))
                            }))
                            .children(expanded.recipients.iter().map(|recipient| {
                                self.hint(recipient.display_name.as_ref().map_or_else(
                                    || recipient.address.clone(),
                                    |name| format!("{name} · {}", recipient.address),
                                ))
                            }))
                    }))
            }))
    }
}
