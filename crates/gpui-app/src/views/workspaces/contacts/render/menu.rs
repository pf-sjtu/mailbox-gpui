use super::{ContactDto, WorkspacesView, primary_email};
use crate::{actions::catalog::ActionId as Id, views::ui::context_menu::MenuItem};
use gpui_kit::{Context, Window};

impl WorkspacesView {
    pub(super) fn contact_menu_items(
        &self,
        contact: &ContactDto,
        writable: bool,
        cx: &Context<Self>,
    ) -> Vec<MenuItem> {
        let id = contact.contact_id.clone();
        let edit = id.clone();
        let remove = id.clone();
        let vip_id = id.clone();
        let group_contact = contact.contact_id.clone();
        let group_owner = contact.account_id.clone();
        let allowed = !contact.is_deleted;
        let mut items = vec![
            self.menu_item(Id::ViewContact, allowed, cx, move |this, _, cx| {
                this.contacts.detail = Some(id.clone());
                cx.notify();
            }),
        ];
        if let Some(address) = primary_email(contact)
            .filter(|_| allowed)
            .map(|entry| entry.address.clone())
        {
            let to = address.clone();
            items.push(self.menu_item(
                Id::WriteAddress,
                self.writable(),
                cx,
                move |this, w, cx| {
                    this.write_contact(to.clone(), w, cx);
                },
            ));
            items.push(
                self.menu_item(Id::CopyAddress, self.idle(), cx, move |this, _, cx| {
                    this.copy(address.clone(), cx);
                }),
            );
        }
        if allowed {
            let group_reason = if self.contacts.groups.is_empty() {
                Some(self.text(
                    "此账户还没有联系人分组",
                    "This account has no contact groups",
                ))
            } else {
                (!writable).then(|| self.action_blocked_reason())
            };
            items.push(self.menu_item_with_reason(
                Id::ContactGroup,
                group_reason,
                cx,
                move |this, w, cx| {
                    this.choose_contact_group(&group_owner, &group_contact, w, cx);
                },
            ));
            let vip = if contact.vip {
                Id::ContactUnvip
            } else {
                Id::ContactVip
            };
            items.push(self.menu_item(vip, writable, cx, move |this, w, cx| {
                this.toggle_vip(&vip_id, w, cx);
            }));
            items.push(
                self.menu_item(Id::EditContact, writable, cx, move |this, w, cx| {
                    this.edit_contact(Some(&edit), w, cx);
                }),
            );
        }
        if allowed {
            items.push(
                self.menu_item(Id::DeleteContact, writable, cx, move |this, w, cx| {
                    this.change_contact_deleted(remove.clone(), false, w, cx);
                }),
            );
        }
        items
    }

    fn choose_contact_group(
        &mut self,
        account: &str,
        contact: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Ok(account_id), Ok(contact_id)) =
            (account.parse::<uuid::Uuid>(), contact.parse::<uuid::Uuid>())
        else {
            return;
        };
        let groups = self
            .contacts
            .groups
            .iter()
            .filter(|group| group.account_id == account)
            .map(|group| (group.group_id.clone(), group.name.clone()))
            .collect::<Vec<_>>();
        let choices = groups
            .iter()
            .map(|(id, name)| (id.as_str(), name.as_str()))
            .collect::<Vec<_>>();
        let Some((default, _)) = choices.first() else {
            return;
        };
        let title = Id::ContactGroup.spec().label(self.snapshot.i18n);
        self.form(
            title,
            "",
            self.text("添加", "Add"),
            vec![crate::views::workspaces::widgets::FieldSpec::choice(
                self.text("选择分组", "Choose group"),
                *default,
                &choices,
            )],
            move |this, values, w, cx| {
                let Ok(group_id) = values[0].parse::<uuid::Uuid>() else {
                    return;
                };
                this.blocking(
                    move || {
                        mailbox_service::contacts::contact_group_add_member(
                            account_id, group_id, contact_id,
                        )
                    },
                    |this, (), w, cx| {
                        this.contacts.expanded = None;
                        this.done(this.text("已加入分组", "Added to group"), w, cx);
                    },
                    w,
                    cx,
                );
            },
            w,
            cx,
        );
    }
}
