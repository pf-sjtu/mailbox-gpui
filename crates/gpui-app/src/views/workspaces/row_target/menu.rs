use super::{super::WorkspacesView, ToolRowScope};
use crate::{
    actions::catalog::ActionId,
    views::ui::context_menu::{self, Menu, MenuItem},
};
use gpui_kit::{Context, Div, InteractiveElement, Stateful, StatefulInteractiveElement, Window};
#[cfg(feature = "ui-harness")]
use gpui_kit::{ParentElement as _, Styled as _};

impl WorkspacesView {
    pub(in crate::views::workspaces) fn menu_row(
        &self,
        row: Stateful<Div>,
        scope: &ToolRowScope,
        title: String,
        items: Vec<MenuItem>,
    ) -> Stateful<Div> {
        debug_assert!(scope.targets().contains(&scope.trigger));
        #[cfg(feature = "ui-harness")]
        let row = {
            let id = format!("b4-tool-{:?}", scope.trigger.object);
            row.relative().child(
                gpui_kit::canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        if bounds.center().y < window.viewport_size().height {
                            crate::harness::record_polish_target(id, bounds);
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
        };
        let menu = Menu { title, items };
        context_menu::trigger_at(
            row.focusable().tab_stop(true),
            move |_, _, _| menu.clone(),
            true,
            self.shell.clone(),
        )
    }

    pub(in crate::views::workspaces) fn menu_item(
        &self,
        id: ActionId,
        enabled: bool,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> MenuItem {
        let reason = (!enabled).then(|| self.action_blocked_reason());
        self.menu_item_with_reason(id, reason, cx, action)
    }

    pub(in crate::views::workspaces) fn action_blocked_reason(&self) -> &'static str {
        if !self.idle() {
            self.text("请等待当前操作完成", "Wait for the current operation")
        } else if !self.writable() {
            self.text("当前为观察模式", "Observation mode is active")
        } else {
            self.text("此对象当前不可修改", "This item cannot be changed")
        }
    }

    pub(in crate::views::workspaces) fn menu_item_with_reason(
        &self,
        id: ActionId,
        reason: Option<&'static str>,
        cx: &Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> MenuItem {
        let workspace = cx.weak_entity();
        MenuItem::action(id, self.snapshot.i18n, move |_, w, cx| {
            let _ = workspace.update(cx, |view, cx| {
                if view.idle() && !view.snapshot.locked {
                    action(view, w, cx);
                }
            });
        })
        .with_unavailability(reason)
    }
}
