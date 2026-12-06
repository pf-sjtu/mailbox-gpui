//! 固定标题或底栏之间的可聚焦滚动区。调用方为每个视图保留独立句柄。
//! 仅当内容区自身聚焦时拦截滚动键，让内嵌的输入控件保留编辑按键。

use crate::theme::{FONT_SIZES, MailboxTheme, SPACING};
use gpui_kit::{
    Div, ElementId, FocusHandle, InteractiveElement, IntoElement, ParentElement, Pixels, Role,
    ScrollHandle, Stateful, StatefulInteractiveElement, Styled,
    component::scroll::{Scrollbar, ScrollbarMode},
    div, point, px, rgb,
};

pub(in crate::views) fn region(
    id: impl Into<ElementId>,
    hint: &'static str,
    focus: &FocusHandle,
    scroll: &ScrollHandle,
    content: impl IntoElement,
    theme: MailboxTheme,
) -> Stateful<Div> {
    viewport(id, hint, focus, scroll, div().child(content), theme)
}

pub(in crate::views) fn viewport(
    id: impl Into<ElementId>,
    hint: &'static str,
    focus: &FocusHandle,
    scroll: &ScrollHandle,
    content: Div,
    theme: MailboxTheme,
) -> Stateful<Div> {
    let keys_focus = focus.clone();
    let keys_scroll = scroll.clone();
    div()
        .id(id)
        .role(Role::Group)
        .aria_label(hint)
        .track_focus(focus)
        .tab_stop(true)
        .relative()
        .flex()
        .flex_col()
        .min_h_0()
        .min_w_0()
        .border_1()
        .border_color(rgb(theme.surface_raised))
        .focus_visible(move |style| style.border_color(rgb(theme.ring)))
        .on_key_down(move |event, window, cx| {
            if !keys_focus.is_focused(window) {
                return;
            }
            let offset = keys_scroll.offset();
            if let Some(y) = scroll_destination(
                &event.keystroke.key,
                offset.y,
                keys_scroll.max_offset().y,
                keys_scroll.bounds().size.height,
            ) {
                keys_scroll.set_offset(point(offset.x, y));
                window.refresh();
                window.prevent_default();
                cx.stop_propagation();
            }
        })
        .child(
            content
                .id("scroll-viewport")
                .min_h_0()
                .min_w_0()
                .pr(px(SPACING[1]))
                .overflow_y_scroll()
                .track_scroll(scroll),
        )
        .child(Scrollbar::vertical(scroll).mode(ScrollbarMode::Always))
}

pub(in crate::views) fn hint(text: &'static str, theme: MailboxTheme) -> Div {
    div()
        .flex_shrink_0()
        .px(px(SPACING[4]))
        .text_size(px(FONT_SIZES[1]))
        .text_color(rgb(theme.muted))
        .child(text)
}

pub(super) fn scroll_destination(
    key: &str,
    current: Pixels,
    max: Pixels,
    height: Pixels,
) -> Option<Pixels> {
    let y = match key {
        "up" => current + px(32.),
        "down" => current - px(32.),
        "pageup" | "page-up" => current + height * 0.85,
        "pagedown" | "page-down" => current - height * 0.85,
        "home" => px(0.),
        "end" => -max,
        _ => return None,
    };
    Some(y.clamp(-max, px(0.)))
}
