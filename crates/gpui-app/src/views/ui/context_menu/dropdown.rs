//! 窗口内下拉菜单的按钮激活与回焦。
use super::{Menu, Placement};
use crate::views::{shell::Shell, ui::on_activate};
use gpui_kit::{
    App, Bounds, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    RenderOnce, Stateful, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, canvas,
};
use std::{cell::Cell, rc::Rc};

#[derive(IntoElement)]
pub(in crate::views) struct Dropdown {
    id: ElementId,
    control: Stateful<Div>,
    menu: Menu,
    shell: WeakEntity<Shell>,
    disabled: bool,
}

pub(in crate::views) fn dropdown(
    id: impl Into<ElementId>,
    control: Stateful<Div>,
    menu: Menu,
    shell: WeakEntity<Shell>,
) -> Dropdown {
    Dropdown {
        id: id.into(),
        control,
        menu,
        shell,
        disabled: false,
    }
}

impl Dropdown {
    pub(in crate::views) fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for Dropdown {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| {
                cx.focus_handle().tab_index(0).tab_stop(true)
            })
            .read(cx)
            .clone();
        let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let measured = Rc::clone(&bounds);
        let Self {
            id,
            control,
            menu,
            shell,
            disabled,
        } = self;
        #[cfg(feature = "ui-harness")]
        let recorded = (id.clone(), focus.clone());
        let control = control.accessibility_id(id.to_string()).relative().child(
            canvas(
                move |bounds, _, _| {
                    measured.set(bounds);
                    #[cfg(feature = "ui-harness")]
                    crate::harness::record_dropdown_focus(&recorded.0, &recorded.1, bounds);
                },
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0(),
        );
        if disabled {
            control
                .tab_stop(false)
                .opacity(0.45)
                .cursor_not_allowed()
                .a11y_synthetic_children(|builder| builder.parent_node().set_disabled())
        } else {
            on_activate(control.track_focus(&focus), move |window, cx| {
                let _ = shell.update(cx, |shell, cx| {
                    focus.focus(window, cx);
                    shell.show_menu(menu.clone(), Placement::Dropdown(bounds.get()), window, cx);
                    cx.stop_propagation();
                });
            })
        }
    }
}
