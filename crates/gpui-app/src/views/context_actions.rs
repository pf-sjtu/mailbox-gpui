//! 邮件与导航的上下文操作，复用现有服务入口。
use super::{
    operations::Operation,
    overlays::Overlay,
    reader::MailSelection,
    shell::Shell,
    tr,
    ui::context_menu::{Menu, MenuItem},
};
use crate::actions::{Command, catalog::ActionId};
use gpui_kit::{Context, Window};

mod mail;

impl Shell {
    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_b4_temp_menu(&self, mail: bool, cx: &mut Context<Self>) -> bool {
        self.workspaces_view
            .update(cx, |view, cx| view.harness_b4_temp_menu(mail, cx))
    }

    pub(super) fn tool_context_menu(&self, route: super::WorkspaceRoute) -> Menu {
        let pin = if self.pinned_tool == Some(route) {
            ActionId::UnpinTool
        } else {
            ActionId::PinTool
        };
        Menu {
            title: route.label(self.i18n).to_owned(),
            items: vec![
                MenuItem::action(ActionId::OpenTool, self.i18n, move |this, w, cx| {
                    this.navigate(route, w, cx);
                }),
                MenuItem::action(pin, self.i18n, move |this, w, cx| {
                    this.toggle_pinned_tool(route, w, cx);
                }),
            ],
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "邮件动作按菜单阅读顺序组装并复用同一对象快照"
    )]
    pub(super) fn row_context_menu(&mut self, row: &MailSelection) -> Menu {
        let was_checked = self.state.checked.contains(&row.id);
        let rows = self.drag_selection(row);
        if !was_checked && !self.state.checked.is_empty() {
            self.state.checked.clear();
            self.state.checked.insert(row.id.clone());
        }
        let single = rows.len() == 1;
        let title = self.mail_menu_title(row, &rows);
        let single_only = tr(self.i18n, "请选择一封邮件", "Select one message");
        let reply_reason = self.mail_reply_reason(&rows);
        let selected = row.clone();
        let mut items = vec![
            MenuItem::action(ActionId::OpenMail, self.i18n, move |this, w, cx| {
                this.open_list_mail(selected.clone(), w, cx);
            })
            .disabled_if(!single, single_only),
        ];
        let show_keys = single
            && self
                .reading
                .as_ref()
                .is_some_and(|reading| reading.mail.id == row.id);
        let key = |action, item: MenuItem| {
            if show_keys {
                item.with_keys(action)
            } else {
                item
            }
        };
        for (action, command) in [
            (ActionId::Reply, Command::Reply),
            (ActionId::ReplyAll, Command::ReplyAll),
            (ActionId::Forward, Command::Forward),
        ] {
            let row = row.clone();
            items.push(key(
                action,
                MenuItem::action(action, self.i18n, move |this, w, cx| {
                    this.reply_from_row(row.clone(), command, w, cx);
                })
                .with_unavailability(reply_reason),
            ));
        }
        for action in [
            Self::mail_command_action(Command::ToggleRead, &rows).expect("已读动作"),
            Self::mail_command_action(Command::ToggleStar, &rows).expect("星标动作"),
            ActionId::Snooze,
            ActionId::Move,
            ActionId::Archive,
            ActionId::Label,
            ActionId::DeleteMail,
        ] {
            items.push(key(action, self.mail_action_item(action, &rows)));
        }
        Menu { title, items }
    }

    pub(super) fn mail_menu_title(&self, row: &MailSelection, rows: &[MailSelection]) -> String {
        if rows.len() == 1 {
            return row.subject.clone();
        }
        let accounts: Vec<_> = self
            .state
            .accounts
            .iter()
            .filter(|account| rows.iter().any(|row| row.account_id == account.account_id))
            .map(|account| {
                if account.display_name.is_empty() {
                    &account.email
                } else {
                    &account.display_name
                }
            })
            .cloned()
            .collect();
        let mut title = format!("{} {}", rows.len(), tr(self.i18n, "封邮件", "messages"));
        if accounts.len() > 1 {
            title.push_str(" · ");
            title.push_str(&accounts.join(" / "));
        }
        title
    }

    pub(super) fn mail_write_reason(&self, rows: &[MailSelection]) -> Option<&'static str> {
        if rows.is_empty() {
            return Some(tr(self.i18n, "请先选择邮件", "Select messages first"));
        }
        let writable = self.writable()
            && rows.iter().all(|mail| {
                self.state.accounts.iter().any(|account| {
                    account.account_id == mail.account_id && !account.policy_read_only
                })
            });
        (!writable).then(|| {
            tr(
                self.i18n,
                "所选邮件不可修改",
                "Selected messages are read-only",
            )
        })
    }

    pub(super) fn mail_reply_reason(&self, rows: &[MailSelection]) -> Option<&'static str> {
        if rows.len() != 1 {
            return Some(tr(self.i18n, "请选择一封邮件", "Select one message"));
        }
        if let Some(reason) = self.mail_write_reason(rows) {
            return Some(reason);
        }
        if self.composer.is_open() {
            return Some(tr(
                self.i18n,
                "请先关闭当前撰写窗口",
                "Close the current draft first",
            ));
        }
        self.state
            .accounts
            .iter()
            .any(|account| account.account_id == rows[0].account_id && account.receive_only)
            .then(|| {
                tr(
                    self.i18n,
                    "此账户只能收信",
                    "This account can only receive mail",
                )
            })
    }

    pub(super) fn mail_move_reason(&self, rows: &[MailSelection]) -> Option<&'static str> {
        self.mail_write_reason(rows).or_else(|| {
            let first = rows.first()?;
            rows.iter()
                .any(|row| row.account_id != first.account_id)
                .then(|| {
                    tr(
                        self.i18n,
                        "只能移动同一账户的邮件",
                        "Select messages from one account",
                    )
                })
        })
    }

    fn reply_from_row(
        &mut self,
        row: MailSelection,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.composer.is_open()
            || self
                .reading
                .as_ref()
                .is_some_and(|reading| reading.mail.id == row.id && reading.request.is_none())
        {
            self.new_mail(command, window, cx);
            return;
        }
        let id = row.id.clone();
        if self
            .reading
            .as_ref()
            .is_none_or(|reading| reading.mail.id != id)
        {
            self.open_list_mail(row, window, cx);
        }
        self.pending_row_reply = Some((id, command));
    }

    pub(super) fn account_context_menu(&self, id: &str) -> Menu {
        let account = self
            .state
            .accounts
            .iter()
            .find(|account| account.account_id == id);
        let title = account.map_or_else(String::new, |account| {
            if account.display_name.is_empty() {
                account.email.clone()
            } else {
                account.display_name.clone()
            }
        });
        let can_create = self.writable()
            && account
                .is_some_and(|account| account.protocol == "ImapSmtp" && !account.policy_read_only);
        let sync = id.to_owned();
        let settings = id.to_owned();
        let create = id.to_owned();
        Menu {
            title,
            items: vec![
                MenuItem::action(ActionId::SyncAccount, self.i18n, move |this, w, cx| {
                    this.sync_account(Some(&sync), w, cx);
                })
                .with_unavailability(self.sync_unavailable(Some(id))),
                MenuItem::action(ActionId::NewFolder, self.i18n, move |this, w, cx| {
                    this.show_overlay(Overlay::FolderCreate(create.clone(), None), w, cx);
                })
                .disabled_if(
                    !can_create,
                    tr(
                        self.i18n,
                        "此账户不可新建文件夹",
                        "This account cannot create folders",
                    ),
                ),
                MenuItem::action(ActionId::AccountSettings, self.i18n, move |this, w, cx| {
                    this.open_account_setting(&settings, w, cx);
                }),
            ],
        }
    }

    pub(super) fn empty_folder_scope(&self, id: &str) -> Option<(bool, Option<&'static str>)> {
        let folder = self
            .state
            .folders
            .values()
            .flatten()
            .find(|folder| folder.folder_id == id)?;
        if !folder.can_empty && !folder.can_assign_empty {
            return None;
        }
        let writable = self.writable()
            && self.state.accounts.iter().any(|account| {
                account.account_id == folder.account_id && !account.policy_read_only
            });
        let reason = if writable {
            (!folder.can_empty).then(|| self.i18n.text("native.folder.emptyNeedsRole"))
        } else {
            Some(tr(
                self.i18n,
                "当前没有写入权限",
                "Write access unavailable",
            ))
        };
        let remote = !folder.local_only
            && self.state.accounts.iter().any(|account| {
                account.account_id == folder.account_id
                    && matches!(account.protocol.as_str(), "ImapSmtp" | "Exchange")
            });
        Some((!remote, reason))
    }

    #[allow(clippy::too_many_lines, reason = "文件夹菜单项按显示顺序声明")]
    pub(super) fn folder_context_menu(&self, id: &str) -> Menu {
        let entry = self
            .state
            .folders
            .values()
            .flatten()
            .find(|folder| folder.folder_id == id);
        let account = entry.and_then(|folder| {
            self.state
                .accounts
                .iter()
                .find(|account| account.account_id == folder.account_id)
        });
        let writable = self.writable() && account.is_some_and(|account| !account.policy_read_only);
        let local = entry.is_some_and(|folder| folder.local_only);
        let can_create = writable
            && account.is_some_and(|account| account.protocol == "ImapSmtp")
            && entry.is_some_and(|folder| !folder.local_only);
        let regular = entry.is_some_and(|folder| !folder.system);
        let mutable = writable
            && regular
            && (local || account.is_some_and(|account| account.protocol == "ImapSmtp"));
        let unavailable = if regular {
            tr(
                self.i18n,
                "此文件夹不可修改",
                "This folder cannot be modified",
            )
        } else {
            tr(self.i18n, "系统文件夹不可修改", "System folder")
        };
        let account = entry.map_or_else(String::new, |folder| folder.account_id.clone());
        let parent = id.to_owned();
        let rename = id.to_owned();
        let read = id.to_owned();
        let delete = id.to_owned();
        let mut menu = Menu {
            title: self.folder_label(id),
            items: vec![
                MenuItem::action(ActionId::NewSubfolder, self.i18n, move |this, w, cx| {
                    this.show_overlay(
                        Overlay::FolderCreate(account.clone(), Some(parent.clone())),
                        w,
                        cx,
                    );
                })
                .disabled_if(
                    !can_create,
                    tr(
                        self.i18n,
                        "此文件夹不可新建子文件夹",
                        "Subfolders cannot be created here",
                    ),
                ),
                MenuItem::action(ActionId::RenameFolder, self.i18n, move |this, w, cx| {
                    this.show_overlay(Overlay::FolderRename(rename.clone()), w, cx);
                })
                .disabled_if(!mutable, unavailable)
                .local_if(local),
                MenuItem::action(ActionId::MarkFolderRead, self.i18n, move |this, w, cx| {
                    this.mark_folder_read(read.clone(), w, cx);
                })
                .disabled_if(!writable, unavailable)
                .local_if(local),
                MenuItem::action(ActionId::DeleteFolder, self.i18n, move |this, w, cx| {
                    this.show_overlay(Overlay::FolderDelete(delete.clone()), w, cx);
                })
                .disabled_if(!mutable, unavailable)
                .local_if(local),
            ],
        };
        let can_empty = entry.is_some_and(|folder| folder.can_empty);
        let can_assign = entry.is_some_and(|folder| folder.can_assign_empty);
        if let Some((local, reason)) = self.empty_folder_scope(id) {
            let id = id.to_owned();
            menu.items.push(
                MenuItem::action(ActionId::EmptyFolder, self.i18n, move |this, w, cx| {
                    this.confirm_empty_folder(id.clone(), w, cx);
                })
                .with_unavailability(reason)
                .local_if(local),
            );
        }
        if can_assign && !can_empty {
            for (key, role) in [
                (ActionId::AssignTrash, mailbox_core::SpecialUse::Trash),
                (ActionId::AssignJunk, mailbox_core::SpecialUse::Junk),
            ] {
                let id = id.to_owned();
                menu.items.push(
                    MenuItem::action(key, self.i18n, move |this, w, cx| {
                        this.show_overlay(Overlay::FolderEmptyRole(id.clone(), Some(role)), w, cx);
                    })
                    .disabled_if(!writable, unavailable),
                );
            }
        }
        if entry.is_some_and(|folder| folder.user_empty_role) {
            let id = id.to_owned();
            menu.items.push(
                MenuItem::action(ActionId::RevokeRole, self.i18n, move |this, w, cx| {
                    this.show_overlay(Overlay::FolderEmptyRole(id.clone(), None), w, cx);
                })
                .disabled_if(!writable, unavailable),
            );
        }
        menu
    }
}
