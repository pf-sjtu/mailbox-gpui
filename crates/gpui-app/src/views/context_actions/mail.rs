//! 统一解析选定邮件的组织动作。
use super::{ActionId, Context, MenuItem, Operation, Overlay, Shell, Window};
use crate::{
    actions::{Command, catalog::Scope},
    views::reader::MailSelection,
};

impl Shell {
    pub(in crate::views) fn mail_command_action(
        command: Command,
        rows: &[MailSelection],
    ) -> Option<ActionId> {
        Some(match command {
            Command::ToggleRead if rows.iter().all(|row| row.seen) => ActionId::MarkUnread,
            Command::ToggleRead => ActionId::MarkRead,
            Command::ToggleStar if rows.iter().all(|row| row.starred) => ActionId::RemoveStar,
            Command::ToggleStar => ActionId::AddStar,
            Command::MoveMessage => ActionId::Move,
            Command::LabelMessage => ActionId::Label,
            Command::SnoozeMessage => ActionId::Snooze,
            Command::DeleteMessage => ActionId::DeleteMail,
            Command::Archive => ActionId::Archive,
            _ => return None,
        })
    }

    pub(in crate::views) fn mail_action_reason(
        &self,
        action: ActionId,
        rows: &[MailSelection],
    ) -> Option<&'static str> {
        if self.locked {
            return Some(super::tr(self.i18n, "应用已锁定", "Mailbox is locked"));
        }
        if action == ActionId::Move {
            self.mail_move_reason(rows)
        } else {
            self.mail_write_reason(rows)
        }
    }

    pub(in crate::views) fn mail_action_scope(
        &self,
        action: ActionId,
        rows: &[MailSelection],
    ) -> Scope {
        if !rows.is_empty()
            && rows.iter().all(|row| {
                self.state.accounts.iter().any(|account| {
                    account.account_id == row.account_id && account.protocol == "Pop3"
                })
            })
        {
            Scope::Local
        } else {
            action.spec().scope
        }
    }

    pub(in crate::views) fn mail_scope_label(&self, scope: Scope) -> &'static str {
        self.i18n.text(match scope {
            Scope::Local => "native.b4.local",
            Scope::Remote => "native.b4.remote",
        })
    }

    pub(in crate::views) fn mail_action_item(
        &self,
        action: ActionId,
        rows: &[MailSelection],
    ) -> MenuItem {
        let reason = self.mail_action_reason(action, rows);
        let scope = self.mail_action_scope(action, rows);
        let rows = rows.to_vec();
        MenuItem::action(action, self.i18n, move |this, window, cx| {
            this.run_mail_action(action, rows.clone(), window, cx);
        })
        .with_unavailability(reason)
        .local_if(scope == Scope::Local)
    }

    pub(in crate::views) fn run_mail_action(
        &mut self,
        action: ActionId,
        rows: Vec<MailSelection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mail_action_reason(action, &rows).is_some() {
            return;
        }
        match action {
            ActionId::MarkRead | ActionId::MarkUnread => {
                self.operate(
                    Operation::Read(action == ActionId::MarkRead),
                    rows,
                    window,
                    cx,
                );
            }
            ActionId::AddStar | ActionId::RemoveStar => {
                self.operate(
                    Operation::Star(action == ActionId::AddStar),
                    rows,
                    window,
                    cx,
                );
            }
            ActionId::Archive => self.operate(Operation::Archive, rows, window, cx),
            ActionId::Move => self.show_overlay(Overlay::Move(rows), window, cx),
            ActionId::Snooze => self.show_overlay(Overlay::Snooze(rows), window, cx),
            ActionId::Label => self.show_overlay(Overlay::Label(rows), window, cx),
            ActionId::DeleteMail => self.show_overlay(Overlay::Delete(rows), window, cx),
            _ => unreachable!("不是邮件组织动作"),
        }
    }
}
