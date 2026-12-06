use super::{
    outbox_rules::targets,
    overlays::Overlay,
    shell::Shell,
    ui::context_menu::{Menu, MenuItem},
};
use crate::{actions::catalog::ActionId, theme::SPACING};
use gpui_kit::{Context, Div, ParentElement, Styled, Window, div, px};
use mailbox_service::message::{self, OutboxControl};

pub(super) const ACTIONS: [(OutboxControl, ActionId); 3] = [
    (OutboxControl::Retry, ActionId::RetryOutbox),
    (OutboxControl::Verify, ActionId::VerifyOutbox),
    (OutboxControl::Discard, ActionId::DiscardOutbox),
];

impl Shell {
    pub(super) fn outbox_batch_bar(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .gap(px(4.))
            .px(px(SPACING[2]))
            .pb(px(4.))
            .children(ACTIONS.into_iter().filter_map(|(action, label)| {
                let entries = targets(&self.outbox, &self.outbox_ui.checked, action);
                if !self.writable() || entries.is_empty() {
                    return None;
                }
                Some(self.button(
                    label.spec().label(self.i18n),
                    label.spec().label(self.i18n),
                    false,
                    move |this, window, cx| {
                        this.request_outbox_action(entries.clone(), action, window, cx);
                    },
                    cx,
                ))
            }))
    }

    pub(super) fn open_outbox_menu(
        &mut self,
        id: &str,
        position: gpui_kit::Point<gpui_kit::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.outbox.iter().find(|row| row.id == id) else {
            return;
        };
        if !self.outbox_ui.checked.contains(id) {
            self.outbox_ui.checked.clear();
            self.outbox_ui.checked.insert(id.to_owned());
        }
        self.outbox_ui.selected = Some(id.to_owned());
        self.outbox_ui.show_code = false;
        let title = row
            .subject
            .clone()
            .unwrap_or_else(|| self.i18n.text("mail.noSubject").to_owned());
        let writable = self.writable();
        let account = row.account.clone();
        let source = row.draft.clone();
        let scheduled = row.scheduled();
        let row_id = row.id.clone();
        let mut items = vec![MenuItem::action(
            ActionId::ViewOutbox,
            self.i18n,
            |this, _, cx| {
                this.layout.narrow = super::Pane::Reader;
                cx.notify();
            },
        )];
        if let Some(draft) = source {
            items.push(
                MenuItem::action(ActionId::ResumeOutbox, self.i18n, move |this, w, cx| {
                    this.resume_draft(account.clone(), &draft, w, cx);
                })
                .disabled_if(!writable, self.i18n.text("outbox.actionUnavailable")),
            );
        }
        if scheduled {
            items.push(
                MenuItem::action(ActionId::CancelOutbox, self.i18n, move |this, w, cx| {
                    this.show_overlay(Overlay::CancelSend(row_id.clone()), w, cx);
                })
                .disabled_if(!writable, self.i18n.text("outbox.actionUnavailable")),
            );
        }
        items.extend(ACTIONS.into_iter().map(|(action, id)| {
            let entries = targets(&self.outbox, &self.outbox_ui.checked, action);
            let disabled = !writable || entries.is_empty();
            MenuItem::action(id, self.i18n, move |this, w, cx| {
                this.request_outbox_action(entries.clone(), action, w, cx);
            })
            .disabled_if(disabled, self.i18n.text("outbox.actionUnavailable"))
        }));
        let title = if self.outbox_ui.checked.len() > 1 {
            let mut accounts = self
                .outbox
                .iter()
                .filter(|row| self.outbox_ui.checked.contains(&row.id))
                .map(|row| row.account_label.as_str())
                .collect::<Vec<_>>();
            accounts.sort_unstable();
            accounts.dedup();
            format!(
                "{} · {}",
                self.outbox_ui.checked.len(),
                accounts.join(" / ")
            )
        } else {
            title
        };
        self.open_menu_at(Menu { title, items }, position, None, window, cx);
    }

    pub(super) fn request_outbox_action(
        &mut self,
        entries: Vec<(String, String)>,
        action: OutboxControl,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if entries.is_empty() || !self.writable() {
            return;
        }
        if action == OutboxControl::Discard {
            self.show_overlay(Overlay::DiscardOutbox(entries), window, cx);
        } else {
            self.run_outbox_action(entries, action, window, cx);
        }
    }

    pub(super) fn run_outbox_action(
        &mut self,
        entries: Vec<(String, String)>,
        action: OutboxControl,
        window: &Window,
        cx: &Context<Self>,
    ) {
        if !self.writable() {
            return;
        }
        self.task(
            async move {
                let count = entries.len();
                let mut succeeded = 0;
                for (account, id) in entries {
                    if let (Ok(account), Ok(id)) = (account.parse(), id.parse())
                        && message::control_sync_outbox(account, id, action)
                            .await
                            .is_ok()
                    {
                        succeeded += 1;
                    }
                }
                (succeeded, count)
            },
            window,
            cx,
            |this, (succeeded, count), window, cx| {
                let result = this
                    .i18n
                    .text("outbox.actionResult")
                    .replace("{succeeded}", &succeeded.to_string())
                    .replace("{count}", &count.to_string());
                this.report(result, cx);
                this.refresh_outbox(window, cx);
            },
        );
    }
}
