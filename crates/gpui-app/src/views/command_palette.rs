//! 键盘命令和搜索式命令面板共享一套动作。
use super::{Pane, WorkspaceRoute, overlays::Overlay, reader::MailSelection, shell::Shell, tr};
use crate::{actions::Command, theme::ListDensity};
use gpui_kit::{Context, Focusable, Window};

mod panel;
pub(super) use panel::PaletteState;

impl Shell {
    pub(super) fn command_targets(&self) -> Vec<MailSelection> {
        self.candidates(!self.state.checked.is_empty())
    }

    pub(super) fn sync_unavailable(&self, account: Option<&str>) -> Option<&'static str> {
        let key = if self.locked {
            return Some(tr(self.i18n, "应用已锁定", "Mailbox is locked"));
        } else if !self.writable() {
            "native.b5a.syncReadOnly"
        } else if self.state.accounts.is_empty() {
            "native.b5a.syncNoAccounts"
        } else if account.is_some_and(|id| {
            !self
                .state
                .accounts
                .iter()
                .any(|account| account.account_id == id)
        }) {
            "native.b5a.syncMissingAccount"
        } else {
            return None;
        };
        Some(self.i18n.text(key))
    }

    pub(super) fn command_enabled(&self, command: Command) -> bool {
        self.command_unavailable(command).is_none()
    }

    pub(super) fn command_unavailable(&self, command: Command) -> Option<&'static str> {
        if self.locked {
            return Some(tr(self.i18n, "应用已锁定", "Mailbox is locked"));
        }
        let has_mail = self.reading.is_some() && self.route == WorkspaceRoute::Mail;
        let enabled = match command {
            Command::Reply | Command::ReplyAll | Command::Forward => {
                return self.mail_reply_reason(
                    &self
                        .reading
                        .as_ref()
                        .filter(|_| has_mail)
                        .map(|reading| vec![reading.mail.clone()])
                        .unwrap_or_default(),
                );
            }
            Command::MoveMessage
            | Command::Archive
            | Command::LabelMessage
            | Command::SnoozeMessage
            | Command::DeleteMessage
            | Command::ToggleStar
            | Command::ToggleRead => {
                let rows = if self.route == WorkspaceRoute::Mail {
                    self.command_targets()
                } else {
                    Vec::new()
                };
                let action = Self::mail_command_action(command, &rows).expect("邮件组织动作");
                return self.mail_action_reason(action, &rows);
            }
            Command::FindInMessage => {
                has_mail && !self.composer.is_visible() && !self.layout.collapsed(Pane::Reader)
            }
            Command::ToggleSelect => has_mail,
            Command::NextMessage | Command::PrevMessage => {
                self.route == WorkspaceRoute::Mail && !self.state.messages.is_empty()
            }
            Command::ComposeNew => {
                self.writable()
                    && self
                        .state
                        .accounts
                        .iter()
                        .any(|a| !a.receive_only && !a.policy_read_only)
            }
            Command::SyncNow => return self.sync_unavailable(None),
            Command::LockApp => self.lock_enabled,
            _ => true,
        };
        (!enabled).then(|| {
            tr(
                self.i18n,
                "当前视图或账户不可用",
                "Unavailable in this view or account",
            )
        })
    }

    pub(super) fn command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if command == Command::DismissOverlay {
            if cx.stop_active_drag(window) {
                return;
            }
            if self.context_menu.is_some() {
                self.close_context_menu(window, cx);
                return;
            }
        }
        if self.agent_confirmation.is_open() {
            if command == Command::DismissOverlay {
                self.reject_agent_confirmation(window, cx);
            }
            return;
        }
        if !self.command_enabled(command) {
            return;
        }
        match command {
            Command::CommandPalette => self.show_overlay(Overlay::Commands, window, cx),
            Command::ShowShortcuts => self.show_overlay(Overlay::Shortcuts, window, cx),
            Command::DismissOverlay => self.show_overlay(Overlay::None, window, cx),
            Command::FindInMessage => self.show_reader_find(window, cx),
            Command::FocusSearch => {
                self.navigate(WorkspaceRoute::Mail, window, cx);
                self.layout.narrow = Pane::List;
                self.search.focus_handle(cx).focus(window, cx);
            }
            Command::NextMessage | Command::PrevMessage => {
                let rows = self.visible_rows();
                let position = rows.iter().position(|&index| {
                    self.reading
                        .as_ref()
                        .is_some_and(|r| self.state.messages[index].message_id == r.mail.id)
                });
                let next = position.map_or(0, |index| {
                    if command == Command::NextMessage {
                        (index + 1).min(rows.len().saturating_sub(1))
                    } else {
                        index.saturating_sub(1)
                    }
                });
                if let Some(&index) = rows.get(next) {
                    self.list_scroll
                        .scroll_to_item(next, gpui_kit::ScrollStrategy::Nearest);
                    self.open_list_mail(
                        MailSelection::from(&self.state.messages[index]),
                        window,
                        cx,
                    );
                }
            }
            Command::ComposeNew | Command::Reply | Command::ReplyAll | Command::Forward => {
                self.new_mail(command, window, cx);
            }
            Command::MoveMessage
            | Command::LabelMessage
            | Command::SnoozeMessage
            | Command::DeleteMessage
            | Command::Archive
            | Command::ToggleStar
            | Command::ToggleRead => {
                let rows = self.command_targets();
                let action = Self::mail_command_action(command, &rows).expect("邮件组织动作");
                self.run_mail_action(action, rows, window, cx);
            }
            Command::ToggleSelect => {
                if let Some(id) = self.reading.as_ref().map(|r| r.mail.id.clone()) {
                    self.check(&id, cx);
                }
            }
            Command::SyncNow => self.sync_account(None, window, cx),
            Command::LockApp => self.lock(window, cx),
            Command::ToggleSidebar => self.toggle_pane(Pane::Sidebar, window, cx),
            Command::ToggleDensity => self.set_density(
                if self.density == ListDensity::Standard {
                    ListDensity::Compact
                } else {
                    ListDensity::Standard
                },
                window,
                cx,
            ),
        }
    }

    pub(crate) fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_overlay(Overlay::None, window, cx);
    }
}
