//! 邮箱界面的按钮、导航及信息层级。
pub(super) mod confirmation;
pub(super) mod context_menu;
pub(super) mod feedback;
pub(super) mod form_row;
pub(super) mod scroll;
pub(super) mod state_control;
pub(super) mod view_state;

#[cfg(test)]
mod b1_tests;
use super::icons::{IconName, icon};
use crate::theme::{AlphaColor, FONT_SIZES, MailboxTheme, RADII, SPACING};
use gpui_kit::{
    AccessibleAction, App, Div, FontWeight, InteractiveElement, ParentElement, SharedString,
    Stateful, StatefulInteractiveElement, Styled, Window, component::tooltip::Tooltip, div,
    prelude::FluentBuilder as _, px, rgb,
};
use std::rc::Rc;

pub(super) const ICON_TARGET: f32 = 28.;
pub(super) const ICON_GROUP_GAP: f32 = 2.;
pub(super) const ROW_ACTIONS_WIDTH: f32 = 4. * ICON_TARGET + 3. * ICON_GROUP_GAP;
pub(super) const ROW_LEAD_HEIGHT: f32 = 24.;
pub(super) const BATCH_TWO_ACTIONS_WIDTH: f32 = 360.;
pub(super) const BATCH_ALL_ACTIONS_WIDTH: f32 = 740.;
pub(crate) const READER_INSET: f32 = SPACING[5];
pub(crate) const READER_TEXT_WIDTH: f32 = 760.;
pub(super) const WORKSPACE_CONTENT_WIDTH: f32 = 960.;
pub(super) const COMPACT_HEIGHT: f32 = 540.;
pub(super) const COMPACT_READER_TOOLBAR: f32 = 32.;

pub(super) fn importance_flag(color: u32) -> impl gpui_kit::IntoElement {
    icon(IconName::Flag, 13., color)
}

fn button_base(id: impl Into<gpui_kit::ElementId>, t: MailboxTheme) -> Stateful<Div> {
    div()
        .id(id)
        .role(gpui_kit::Role::Button)
        .focusable()
        .tab_stop(true)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(SPACING[1]))
        .rounded(px(RADII[0]))
        .whitespace_nowrap()
        .text_size(px(FONT_SIZES[2]))
        .cursor_pointer()
        .focus_visible(move |s| s.border_color(rgb(t.ring)))
}

pub(super) fn on_activate(
    control: Stateful<Div>,
    action: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let pointer_or_keyboard = Rc::new(action);
    let accessible = Rc::clone(&pointer_or_keyboard);
    control
        .on_click(move |_, window, cx| pointer_or_keyboard(window, cx))
        .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
            accessible(window, cx);
        })
}

pub(crate) fn primary(
    id: impl Into<gpui_kit::ElementId>,
    title: impl Into<SharedString>,
    t: MailboxTheme,
) -> Stateful<Div> {
    let title = title.into();
    primary_base(id, t).aria_label(title.clone()).child(title)
}

fn primary_base(id: impl Into<gpui_kit::ElementId>, t: MailboxTheme) -> Stateful<Div> {
    let (fill, text) = (t.primary, t.primary_foreground);
    button_base(id, t)
        .h(px(34.))
        .flex_shrink_0()
        .px(px(SPACING[3]))
        .rounded(px(RADII[1]))
        .border_1()
        .border_color(rgb(fill))
        .bg(rgb(fill))
        .text_color(rgb(text))
        .hover(move |s| {
            s.bg(AlphaColor {
                rgb: fill,
                opacity: 0.86,
            }
            .hsla())
        })
}

pub(super) fn primary_icon(
    id: impl Into<gpui_kit::ElementId>,
    title: impl Into<SharedString>,
    name: IconName,
    t: MailboxTheme,
) -> Stateful<Div> {
    let title = title.into();
    primary_base(id, t)
        .aria_label(title.clone())
        .child(icon(name, 15., t.primary_foreground))
        .child(title)
}

pub(crate) fn secondary(
    id: impl Into<gpui_kit::ElementId>,
    title: impl Into<SharedString>,
    t: MailboxTheme,
) -> Stateful<Div> {
    let title = title.into();
    secondary_base(id, t)
        .aria_label(title.clone())
        .child(div().min_w_0().truncate().child(title))
}

fn secondary_base(id: impl Into<gpui_kit::ElementId>, t: MailboxTheme) -> Stateful<Div> {
    button_base(id, t)
        .h(px(30.))
        .max_w_full()
        .px(px(SPACING[2]))
        .border_1()
        .border_color(rgb(t.border))
        .bg(rgb(t.surface_raised))
        .hover(move |s| s.bg(rgb(t.accent)))
}

pub(crate) fn secondary_labeled_icon(
    id: impl Into<gpui_kit::ElementId>,
    title: impl Into<SharedString>,
    name: IconName,
    t: MailboxTheme,
) -> Stateful<Div> {
    let title = title.into();
    secondary_base(id, t)
        .aria_label(title.clone())
        .child(icon(name, 15., t.foreground))
        .child(div().min_w_0().truncate().child(title))
}

pub(crate) fn tooltip(button: Stateful<Div>, label: impl Into<SharedString>) -> Stateful<Div> {
    let label = label.into();
    button
        .aria_label(label.clone())
        .tooltip(move |w, cx| Tooltip::new(label.clone()).build(w, cx))
}

pub(super) fn ghost_icon(
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<SharedString>,
    name: IconName,
    t: MailboxTheme,
) -> Stateful<Div> {
    ghost_icon_color(id, label, name, t.foreground, t)
}

pub(super) fn ghost_icon_color(
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<SharedString>,
    name: IconName,
    color: u32,
    t: MailboxTheme,
) -> Stateful<Div> {
    tooltip(
        button_base(id, t)
            .flex_shrink_0()
            .size(px(ICON_TARGET))
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .hover(move |s| s.bg(rgb(t.accent)))
            .child(icon(name, 15., color)),
        label,
    )
}

pub(super) fn nav_row(
    id: impl Into<gpui_kit::ElementId>,
    text: impl Into<SharedString>,
    name: IconName,
    count: Option<String>,
    selected: bool,
    t: MailboxTheme,
) -> Stateful<Div> {
    let text = text.into();
    nav_row_base(id, text.clone(), name, selected, t)
        .child(div().min_w_0().flex_1().truncate().child(text))
        .when_some(count, |el, count| {
            el.child(
                div()
                    .text_color(rgb(t.muted))
                    .text_size(px(11.))
                    .child(count),
            )
        })
}

fn nav_row_base(
    id: impl Into<gpui_kit::ElementId>,
    text: SharedString,
    name: IconName,
    selected: bool,
    t: MailboxTheme,
) -> Stateful<Div> {
    button_base(id, t)
        .aria_label(text)
        .h(px(30.))
        .flex_shrink_0()
        .min_w_0()
        .justify_start()
        .px(px(SPACING[2]))
        .border_l(px(2.5))
        .border_color(if selected {
            rgb(t.primary).into()
        } else {
            gpui_kit::transparent_black()
        })
        .aria_selected(selected)
        .when(selected, |s| {
            s.bg(rgb(t.sidebar_selected))
                .font_weight(FontWeight::MEDIUM)
        })
        .hover(move |s| s.bg(rgb(t.sidebar_selected)))
        .child(icon(name, 15., t.sidebar_foreground))
}

pub(super) fn quick_filter_row(
    id: &'static str,
    label: &'static str,
    name: IconName,
    count: Option<String>,
    selected: bool,
    t: MailboxTheme,
) -> Stateful<Div> {
    nav_row_base(id, label.into(), name, selected, t)
        .child(div().min_w_0().truncate().child(label))
        .when_some(count, |row, count| {
            row.child(
                div()
                    .flex_shrink_0()
                    .px(px(SPACING[1]))
                    .rounded(px(4.))
                    .bg(rgb(t.surface_raised))
                    .text_size(px(FONT_SIZES[0]))
                    .child(count),
            )
        })
}

pub(super) fn segmented(t: MailboxTheme) -> Div {
    div()
        .flex()
        .min_w_0()
        .items_center()
        .p(px(2.))
        .rounded(px(RADII[1]))
        .bg(rgb(t.secondary))
}

pub(super) fn segment(
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    t: MailboxTheme,
) -> Stateful<Div> {
    let label = label.into();
    tooltip(
        button_base(id, t)
            .h(px(26.))
            .min_w_0()
            .px(px(SPACING[2]))
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .aria_selected(selected)
            .when(selected, |el| {
                el.bg(rgb(if t.dark { t.accent } else { t.surface_raised }))
                    .border_color(rgb(if t.dark { t.muted } else { t.border }))
                    .text_color(rgb(t.foreground))
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .hover(move |s| s.bg(rgb(t.accent)))
            .child(div().truncate().child(label.clone())),
        label,
    )
}

pub(super) fn chip(
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    t: MailboxTheme,
) -> Stateful<Div> {
    let label = label.into();
    chip_titled(id, label.clone(), label, selected, t)
}

pub(super) fn chip_titled(
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<SharedString>,
    title: impl Into<SharedString>,
    selected: bool,
    t: MailboxTheme,
) -> Stateful<Div> {
    tooltip(
        chip_base(id, t)
            .text_color(rgb(if selected { t.foreground } else { t.muted }))
            .aria_selected(selected)
            .when(selected, |el| {
                el.bg(rgb(t.selected)).font_weight(FontWeight::MEDIUM)
            })
            .child(div().truncate().child(label.into())),
        title,
    )
}

pub(super) fn chip_base(id: impl Into<gpui_kit::ElementId>, t: MailboxTheme) -> Stateful<Div> {
    button_base(id, t)
        .h(px(24.))
        .min_w_0()
        .px(px(SPACING[1]))
        .text_size(px(FONT_SIZES[1]))
        .rounded_full()
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .text_color(rgb(t.muted))
        .hover(move |s| s.bg(rgb(t.secondary)))
        .active(move |s| s.bg(rgb(t.selected)))
}

pub(super) fn badge(label: impl Into<SharedString>, ink: u32, t: MailboxTheme) -> Div {
    div()
        .flex()
        .items_center()
        .min_w_0()
        .h(px(20.))
        .px(px(SPACING[1]))
        .rounded_full()
        .bg(rgb(t.secondary))
        .text_color(rgb(ink))
        .text_size(px(FONT_SIZES[0]))
        .child(div().truncate().child(label.into()))
}

pub(super) fn avatar(label: &str, size: f32, t: MailboxTheme) -> Div {
    let initial = label.trim().chars().next().map_or_else(
        || "?".to_owned(),
        |initial| initial.to_uppercase().collect(),
    );
    div()
        .flex()
        .size(px(size))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(rgb(t.secondary))
        .border_1()
        .border_color(rgb(t.border))
        .text_size(px(FONT_SIZES[3]))
        .font_weight(FontWeight::SEMIBOLD)
        .child(initial)
}

pub(super) fn empty_state(
    name: IconName,
    heading: impl Into<SharedString>,
    description: impl Into<SharedString>,
    t: MailboxTheme,
) -> Div {
    let description = description.into();
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .items_center()
        .justify_center()
        .gap(px(SPACING[2]))
        .px(px(SPACING[4]))
        .py(px(SPACING[7]))
        .child(
            div()
                .flex()
                .size(px(44.))
                .rounded(px(RADII[2]))
                .items_center()
                .justify_center()
                .bg(rgb(t.secondary))
                .child(icon(name, 22., t.muted)),
        )
        .child(
            div()
                .text_size(px(FONT_SIZES[5]))
                .font_weight(FontWeight::SEMIBOLD)
                .child(heading.into()),
        )
        .when(!description.is_empty(), |el| {
            el.child(
                div()
                    .text_center()
                    .max_w(px(340.))
                    .text_size(px(FONT_SIZES[2]))
                    .text_color(rgb(t.muted))
                    .child(description),
            )
        })
}

pub(super) fn secondary_icon(
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<SharedString>,
    name: IconName,
    t: MailboxTheme,
) -> Stateful<Div> {
    ghost_icon(id, label, name, t)
        .size(px(30.))
        .bg(rgb(t.surface_raised))
        .border_color(rgb(t.border))
}

pub(super) fn danger(
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<SharedString>,
    t: MailboxTheme,
) -> Stateful<Div> {
    let label = label.into();
    button_base(id, t)
        .aria_label(label.clone())
        .h(px(30.))
        .max_w_full()
        .px(px(SPACING[2]))
        .border_1()
        .border_color(rgb(t.border_soft))
        .text_color(rgb(t.danger))
        .hover(move |s| {
            s.bg(AlphaColor {
                rgb: t.danger,
                opacity: 0.14,
            }
            .hsla())
        })
        .child(div().min_w_0().truncate().child(label))
}
