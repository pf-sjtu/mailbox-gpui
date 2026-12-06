//! 带状态的二元控件。名称、角色和当前值进入无障碍树，标签可单独显示。
//! 用开关表示设置生效状态，用复选框表示选择。操作和持久化由调用方处理。

use super::{IconName, button_base, icon};
use crate::theme::{MailboxTheme, RADII, SPACING};
use gpui_kit::{
    Div, ElementId, InteractiveElement, ParentElement, Role, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Toggled, div, prelude::FluentBuilder as _, px, rgb,
};

pub(in crate::views) fn radio_segment(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    theme: MailboxTheme,
) -> Stateful<Div> {
    let label = label.into();
    super::segment(id, label.clone(), selected, theme)
        .role(Role::RadioButton)
        .aria_label(label)
        .aria_toggled(toggle_value(selected))
}

pub(in crate::views) fn switch(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    theme: MailboxTheme,
) -> Stateful<Div> {
    let label = label.into();
    binary(id, label.clone(), Role::Switch, checked, theme)
        .child(
            div()
                .w(px(30.))
                .h(px(16.))
                .flex()
                .flex_shrink_0()
                .items_center()
                .when(checked, Styled::justify_end)
                .px(px(2.))
                .border_1()
                .border_color(rgb(if checked { theme.primary } else { theme.muted }))
                .rounded(px(8.))
                .bg(rgb(if checked {
                    theme.primary
                } else {
                    theme.surface
                }))
                .child(div().size(px(10.)).rounded(px(5.)).bg(rgb(if checked {
                    theme.primary_foreground
                } else {
                    theme.muted
                }))),
        )
        .child(div().min_w_0().whitespace_normal().child(label))
}

pub(in crate::views) fn checkbox(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    theme: MailboxTheme,
) -> Stateful<Div> {
    binary(id, label, Role::CheckBox, checked, theme).child(
        div()
            .size(px(16.))
            .rounded(px(RADII[0]))
            .flex()
            .justify_center()
            .items_center()
            .border_1()
            .border_color(rgb(if checked { theme.primary } else { theme.muted }))
            .when(checked, |mark| {
                mark.bg(rgb(theme.primary)).child(icon(
                    IconName::Check,
                    12.,
                    theme.primary_foreground,
                ))
            }),
    )
}

fn binary(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    role: Role,
    checked: bool,
    theme: MailboxTheme,
) -> Stateful<Div> {
    button_base(id, theme)
        .role(role)
        .aria_label(label.into())
        .aria_toggled(toggle_value(checked))
        .min_h(px(30.))
        .max_w_full()
        .px(px(SPACING[2]))
        .border_1()
        .border_color(rgb(theme.border))
        .bg(rgb(theme.surface))
        .hover(move |control| control.bg(rgb(theme.surface_raised)))
}

const fn toggle_value(checked: bool) -> Toggled {
    if checked {
        Toggled::True
    } else {
        Toggled::False
    }
}

#[cfg(test)]
mod tests {
    use super::{Toggled, toggle_value};

    #[test]
    fn binary_control_projects_both_toggle_values() {
        assert_eq!(toggle_value(true), Toggled::True);
        assert_eq!(toggle_value(false), Toggled::False);
    }
}
