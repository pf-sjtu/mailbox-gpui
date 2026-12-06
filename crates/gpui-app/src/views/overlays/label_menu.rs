//! 已用标签的选择和对象菜单。
use super::{Overlay, Shell, tr};
use crate::{
    actions::catalog::ActionId,
    theme::SPACING,
    views::{
        operations::Operation,
        reader::MailSelection,
        ui::context_menu::{self, Menu, MenuItem},
    },
};
use gpui_kit::{Context, Div, InteractiveElement, ParentElement, Styled, Window, div, px};

impl Shell {
    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_b4_label_dialog(
        &mut self,
        message: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(row) = self
            .state
            .messages
            .iter()
            .find(|row| row.message_id == message)
            .or_else(|| self.state.messages.first())
        {
            self.show_overlay(Overlay::Label(vec![MailSelection::from(row)]), window, cx);
        }
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_existing_label_focus(&self) -> Option<gpui_kit::FocusHandle> {
        self.label_catalog
            .iter()
            .find(|(name, _)| name == "待复核")
            .map(|(_, focus)| focus.clone())
    }

    pub(super) fn load_label_catalog(&self, w: &Window, cx: &Context<Self>) {
        let Some(Overlay::Label(rows)) = &self.overlay else {
            return;
        };
        let targets = rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>();
        let mut accounts = rows
            .iter()
            .map(|row| row.account_id.clone())
            .collect::<Vec<_>>();
        accounts.sort_unstable();
        accounts.dedup();
        self.join(
            self.service
                .blocking(move || -> Result<Vec<String>, String> {
                    let mut labels = std::collections::BTreeSet::new();
                    for account in accounts {
                        let id = account
                            .parse()
                            .map_err(|error: uuid::Error| error.to_string())?;
                        labels.extend(mailbox_service::message::labels::message_label_catalog(id)?);
                    }
                    Ok(labels.into_iter().collect::<Vec<_>>())
                }),
            w,
            cx,
            move |this, result, _, cx| {
                if let Some(Overlay::Label(rows)) = &this.overlay
                    && rows.iter().map(|row| &row.id).eq(targets.iter())
                    && let Ok(labels) = result
                {
                    this.label_catalog = labels
                        .into_iter()
                        .map(|label| (label, cx.focus_handle()))
                        .collect();
                    cx.notify();
                }
            },
        );
    }

    pub(super) fn label_actions(&self, rows: &[MailSelection], cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .gap(px(SPACING[1]))
            .children(self.label_catalog.iter().map(|(label, focus)| {
                let input = label.clone();
                let label = label.clone();
                let rows = rows.to_vec();
                let button = self
                    .button(
                        format!("label-{label}"),
                        label.clone(),
                        false,
                        move |this, w, cx| {
                            this.prompt
                                .update(cx, |prompt, cx| prompt.set_value(input.clone(), w, cx));
                        },
                        cx,
                    )
                    .track_focus(focus);
                #[cfg(feature = "ui-harness")]
                let button = {
                    let mut button = button;
                    if label == "待复核" {
                        button = button
                            .relative()
                            .child(crate::harness::measure_polish_target("b4-label"));
                    }
                    button
                };
                context_menu::row_trigger(
                    button,
                    move |this, _, _| this.label_context_menu(&label, &rows),
                    cx,
                )
            }))
    }

    fn label_context_menu(&self, label: &str, rows: &[MailSelection]) -> Menu {
        let unavailable = self.mail_write_reason(rows);
        let title = if rows.len() > 1 {
            format!(
                "{label} · {} {}",
                rows.len(),
                tr(self.i18n, "封邮件", "messages")
            )
        } else {
            label.to_owned()
        };
        let items = [
            (ActionId::Label, Operation::AddLabel(label.to_owned())),
            (
                ActionId::RemoveLabel,
                Operation::RemoveLabel(label.to_owned()),
            ),
        ]
        .map(|(action, operation)| {
            let rows = rows.to_vec();
            MenuItem::action(action, self.i18n, move |this, w, cx| {
                this.close_palette(w, cx);
                this.operate(operation.clone(), rows.clone(), w, cx);
            })
            .with_unavailability(unavailable)
        })
        .into();
        Menu { title, items }
    }
}
