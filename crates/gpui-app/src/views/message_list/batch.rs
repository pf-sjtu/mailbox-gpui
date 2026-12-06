//! 批选工具栏使用邮件动作目录和同一选中集。
use super::{Shell, panel_head};
use crate::{
    actions::catalog::ActionId,
    theme::SPACING,
    views::{
        icons::IconName,
        reader::MailSelection,
        ui::{self, context_menu::Menu},
    },
};
use gpui_kit::{
    Bounds, Context, Div, InteractiveElement, ParentElement, Pixels, Stateful,
    StatefulInteractiveElement, Styled, canvas, px,
};
use std::{cell::Cell, rc::Rc};

const ACTIONS: [ActionId; 6] = [
    ActionId::Archive,
    ActionId::DeleteMail,
    ActionId::MarkRead,
    ActionId::MarkUnread,
    ActionId::Move,
    ActionId::Snooze,
];

fn direct_count(width: f32) -> usize {
    if width < ui::BATCH_TWO_ACTIONS_WIDTH {
        1
    } else if width < ui::BATCH_ALL_ACTIONS_WIDTH {
        2
    } else {
        ACTIONS.len()
    }
}

impl Shell {
    pub(super) fn batch_bar(&self, width: f32, cx: &Context<Self>) -> Div {
        let i18n = self.i18n;
        let rows = self.command_targets();
        let (direct, rest) = ACTIONS.split_at(direct_count(width));
        let more = (!rest.is_empty()).then(|| self.batch_more(rest, rows.clone(), cx));
        #[cfg(feature = "ui-harness")]
        let more = more.map(|button| crate::harness::control_target("batch-more", button));
        panel_head(self.theme)
            .gap(px(SPACING[0]))
            .child(
                i18n.text("batch.selectedCount")
                    .replace("${count}", &rows.len().to_string()),
            )
            .child(self.button(
                "clear-selection",
                i18n.text("batch.clearSelection"),
                false,
                |this, _, cx| {
                    this.state.checked.clear();
                    cx.notify();
                },
                cx,
            ))
            .children(
                direct
                    .iter()
                    .copied()
                    .enumerate()
                    .map(|(index, action)| self.batch_button(index, action, &rows, cx)),
            )
            .children(more)
    }

    fn batch_button(
        &self,
        index: usize,
        action: ActionId,
        rows: &[MailSelection],
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let spec = action.spec();
        let label = spec.label(self.i18n);
        let scope = self.mail_scope_label(self.mail_action_scope(action, rows));
        let reason = self.mail_action_reason(action, rows);
        let description =
            reason.map_or_else(|| scope.to_owned(), |reason| format!("{scope} · {reason}"));
        let button = ui::tooltip(
            ui::secondary_labeled_icon(("batch-action", index), label, spec.icon, self.theme),
            format!("{label} · {description}"),
        )
        .aria_label(label)
        .aria_description(description);
        if reason.is_some() {
            return button
                .tab_stop(false)
                .opacity(0.45)
                .cursor_not_allowed()
                .a11y_synthetic_children(|builder| builder.parent_node().set_disabled());
        }
        let rows = rows.to_vec();
        Self::on_control(
            button.tab_index(0),
            move |this, window, cx| this.run_mail_action(action, rows.clone(), window, cx),
            cx,
        )
    }

    fn batch_more(
        &self,
        actions: &'static [ActionId],
        rows: Vec<MailSelection>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let place = Rc::clone(&bounds);
        let button = self.icon_button(
            "batch-more",
            self.i18n.text("native.ui.moreActions"),
            IconName::Ellipsis,
            move |this, window, cx| {
                let menu = this.batch_menu(actions, &rows);
                let anchor = bounds.get();
                this.open_menu_at(menu, anchor.origin, Some(anchor), window, cx);
            },
            cx,
        );
        button.tab_index(0).relative().child(
            canvas(move |bounds, _, _| place.set(bounds), |_, (), _, _| {})
                .absolute()
                .inset_0(),
        )
    }

    fn batch_menu(&self, actions: &[ActionId], rows: &[MailSelection]) -> Menu {
        Menu {
            title: rows
                .first()
                .map_or_else(String::new, |first| self.mail_menu_title(first, rows)),
            items: actions
                .iter()
                .map(|&action| self.mail_action_item(action, rows))
                .collect(),
        }
    }

    #[cfg(feature = "ui-harness")]
    pub(in crate::views) fn harness_all_batch_items(&self) -> Menu {
        self.batch_menu(&ACTIONS, &self.command_targets())
    }
}
