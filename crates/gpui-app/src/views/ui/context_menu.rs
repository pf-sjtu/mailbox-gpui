//! 使用应用主题、在窗口内定位的上下文菜单。
use crate::views::{icons::IconName, shell::Shell};
use crate::{
    actions::catalog::{ActionId, Availability, Group, Scope},
    i18n::I18n,
};
use gpui_kit::{
    Bounds, Context, Div, FocusHandle, InteractiveElement as _, MouseButton, ParentElement as _,
    Pixels, Point, ScrollHandle, SharedString, Size, Stateful, Styled as _, WeakEntity, Window,
    canvas, point, px,
};
use std::{cell::Cell, rc::Rc};

mod dropdown;
#[cfg(feature = "ui-harness")]
mod harness;
mod render;
pub(in crate::views) use dropdown::dropdown;

type Invoke = dyn Fn(&mut Shell, &mut Window, &mut Context<Shell>);
type MenuBuilder = dyn Fn(&mut Shell, &mut Window, &mut Context<Shell>) -> Menu;

#[derive(Clone)]
pub(in crate::views) struct MenuItem {
    pub label: &'static str,
    caption: Option<SharedString>,
    checked: Option<bool>,
    pub unavailable: Option<&'static str>,
    pub danger: bool,
    icon: Option<IconName>,
    shortcut: Option<String>,
    section: bool,
    group: Option<Group>,
    pub(in crate::views) scope: Option<Scope>,
    invoke: Rc<Invoke>,
}

impl MenuItem {
    pub(in crate::views) fn new(
        label: &'static str,
        invoke: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    ) -> Self {
        Self {
            label,
            caption: None,
            checked: None,
            unavailable: None,
            danger: false,
            icon: None,
            shortcut: None,
            section: false,
            group: None,
            scope: None,
            invoke: Rc::new(invoke),
        }
    }

    pub(in crate::views) fn captioned(mut self, caption: impl Into<SharedString>) -> Self {
        self.caption = Some(caption.into());
        self
    }

    pub(in crate::views) fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    pub(in crate::views) const fn in_group(mut self, group: Group) -> Self {
        self.group = Some(group);
        self.danger = matches!(group, Group::Danger);
        self
    }

    pub(in crate::views) fn action(
        id: ActionId,
        i18n: I18n,
        invoke: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    ) -> Self {
        let spec = id.spec();
        let mut item = Self::new(spec.label(i18n), invoke).icon(spec.icon);
        item.group = Some(spec.group);
        item.scope = Some(spec.scope);
        item.danger = spec.group == Group::Danger;
        if spec.local_key.is_some() || matches!(id, ActionId::CopyText | ActionId::SelectBody) {
            item = item.with_keys(id);
        }
        item
    }

    pub(in crate::views) fn with_keys(mut self, action: ActionId) -> Self {
        let keys = action.spec().keys();
        self.shortcut = (!keys.is_empty()).then_some(keys);
        self
    }

    pub(in crate::views) fn local_if(mut self, local: bool) -> Self {
        if local {
            self.scope = Some(Scope::Local);
        }
        self
    }

    pub(in crate::views) fn disabled_if(mut self, condition: bool, reason: &'static str) -> Self {
        self.unavailable = Availability::requires(!condition, reason).reason();
        self
    }

    pub(in crate::views) fn with_unavailability(mut self, reason: Option<&'static str>) -> Self {
        self.unavailable = reason;
        self
    }

    pub(in crate::views) const fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }
}

#[derive(Clone)]
pub(in crate::views) struct Menu {
    pub title: String,
    pub items: Vec<MenuItem>,
}

pub(in crate::views) struct OpenMenu {
    menu: Menu,
    placement: Placement,
    restore: Option<FocusHandle>,
    focus: FocusHandle,
    current: usize,
    initial: usize,
    initial_positioned: Cell<bool>,
    scroll: ScrollHandle,
}

#[derive(Clone, Copy)]
enum Placement {
    Point(Point<Pixels>),
    Row(Bounds<Pixels>),
    Dropdown(Bounds<Pixels>),
}

fn next_item(len: usize, current: usize, backwards: bool) -> usize {
    (current + if backwards { len - 1 } else { 1 }) % len
}

fn menu_origin(row: Bounds<Pixels>, menu: Size<Pixels>, viewport: Size<Pixels>) -> Point<Pixels> {
    let gap = px(6.);
    let right = viewport.width - gap;
    let bottom = viewport.height - gap;
    let x = row.left().clamp(gap, right - menu.width);
    let below = row.bottom() + gap;
    let above = row.top() - gap - menu.height;
    if below + menu.height <= bottom {
        point(x, below)
    } else if row.right() + gap + menu.width <= right {
        point(
            row.right() + gap,
            row.top().clamp(gap, bottom - menu.height),
        )
    } else if above >= gap {
        point(x, above)
    } else if row.left() - gap - menu.width >= gap {
        point(
            row.left() - gap - menu.width,
            row.top().clamp(gap, bottom - menu.height),
        )
    } else if bottom - below >= row.top() - gap - gap {
        point(x, below)
    } else {
        point(x, gap)
    }
}

pub(in crate::views) fn trigger(
    row: Stateful<Div>,
    build: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) -> Menu + 'static,
    cx: &Context<Shell>,
) -> Stateful<Div> {
    trigger_at(row, build, false, cx.weak_entity())
}

pub(in crate::views) fn row_trigger(
    row: Stateful<Div>,
    build: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) -> Menu + 'static,
    cx: &Context<Shell>,
) -> Stateful<Div> {
    trigger_at(row, build, true, cx.weak_entity())
}

pub(in crate::views) fn trigger_at(
    row: Stateful<Div>,
    build: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) -> Menu + 'static,
    anchor_row: bool,
    shell: WeakEntity<Shell>,
) -> Stateful<Div> {
    let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
    let place = Rc::clone(&bounds);
    let build: Rc<MenuBuilder> = Rc::new(build);
    let keyboard = Rc::clone(&build);
    let pointer_bounds = Rc::clone(&bounds);
    let mouse = shell.clone();
    row.relative()
        .child(
            canvas(move |bounds, _, _| place.set(bounds), |_, (), _, _| {})
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
        )
        .on_mouse_down(
            MouseButton::Right,
            move |event: &gpui_kit::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                let _ = mouse.update(cx, |this, cx| {
                    let menu = build(this, window, cx);
                    this.open_menu_at(
                        menu,
                        event.position,
                        anchor_row.then(|| pointer_bounds.get()),
                        window,
                        cx,
                    );
                });
            },
        )
        .on_key_down(move |event: &gpui_kit::KeyDownEvent, window, cx| {
            let key = &event.keystroke;
            if (key.key == "f10" && key.modifiers.shift)
                || matches!(key.key.as_str(), "menu" | "apps" | "contextmenu")
            {
                cx.stop_propagation();
                let bounds = bounds.get();
                let _ = shell.update(cx, |this, cx| {
                    let menu = keyboard(this, window, cx);
                    this.open_menu_at(
                        menu,
                        point(bounds.left(), bounds.bottom()),
                        anchor_row.then_some(bounds),
                        window,
                        cx,
                    );
                });
            }
        })
}

impl Shell {
    pub(in crate::views) fn open_context_menu(
        &mut self,
        menu: Menu,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_menu_at(menu, position, None, window, cx);
    }

    pub(in crate::views) fn open_menu_at(
        &mut self,
        menu: Menu,
        position: Point<Pixels>,
        row: Option<Bounds<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let placement = row.map_or(Placement::Point(position), Placement::Row);
        self.show_menu(menu, placement, window, cx);
    }

    fn show_menu(
        &mut self,
        mut menu: Menu,
        placement: Placement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.locked
            || self.overlay.as_ref().is_some_and(|overlay| {
                !matches!(overlay, crate::views::overlays::Overlay::Label(_))
            })
            || menu.items.is_empty()
        {
            return;
        }
        if menu.items.iter().all(|item| item.group.is_some()) {
            menu.items.sort_by_key(|item| item.group);
            let mut previous = None;
            for item in &mut menu.items {
                item.section = previous.is_some() && item.group != previous;
                previous = item.group;
            }
        }
        let restore = self
            .context_menu
            .as_ref()
            .and_then(|open| open.restore.clone())
            .or_else(|| window.focused(cx));
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let current = menu
            .items
            .iter()
            .position(|item| item.unavailable.is_none())
            .unwrap_or_default();
        self.context_menu = Some(OpenMenu {
            menu,
            placement,
            restore,
            focus,
            current,
            initial: current,
            initial_positioned: Cell::new(false),
            scroll: ScrollHandle::new(),
        });
        cx.notify();
    }

    pub(in crate::views) fn close_context_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(open) = self.context_menu.take() {
            open.restore
                .as_ref()
                .unwrap_or(&self.focus)
                .focus(window, cx);
            cx.notify();
        }
    }

    fn invoke_context_item(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let invoke = self
            .context_menu
            .as_ref()
            .and_then(|open| open.menu.items.get(index))
            .filter(|item| item.unavailable.is_none())
            .map(|item| Rc::clone(&item.invoke));
        if let Some(invoke) = invoke {
            self.close_context_menu(window, cx);
            invoke(self, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{menu_origin, next_item};
    use gpui_kit::{Bounds, point, px, size};

    #[test]
    fn row_menu_uses_space_outside_the_trigger_at_both_window_edges() {
        let viewport = size(px(480.), px(420.));
        let menu = size(px(328.), px(285.));
        let top = Bounds::new(point(px(1.), px(45.)), size(px(478.), px(74.)));
        let bottom = Bounds::new(point(px(1.), px(339.)), size(px(478.), px(74.)));
        for (row, below) in [(top, true), (bottom, false)] {
            let origin = menu_origin(row, menu, viewport);
            assert!(origin.x >= px(6.) && origin.x + menu.width <= viewport.width - px(6.));
            assert!(origin.y >= px(6.) && origin.y + menu.height <= viewport.height - px(6.));
            assert!(if below {
                origin.y > row.bottom()
            } else {
                origin.y + menu.height < row.top()
            });
        }
    }

    #[test]
    fn navigation_can_reveal_disabled_reasons_and_wraps() {
        assert_eq!(next_item(3, 0, false), 1);
        assert_eq!(next_item(3, 2, false), 0);
        assert_eq!(next_item(3, 0, true), 2);
    }
}
