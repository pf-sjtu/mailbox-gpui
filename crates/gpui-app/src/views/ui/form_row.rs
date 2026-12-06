//! 表单布局。标签和校验反馈占独立区域，同行只对齐控件自身。
//! 给窄窗保留字段最小宽度。多字段按各自标签成列，提交操作放在控件行或下一行。

use crate::theme::{FONT_SIZES, SPACING};
use gpui_kit::{AnyElement, Div, IntoElement, ParentElement, SharedString, Styled, div, px};

pub(in crate::views) fn control_line() -> Div {
    div().flex().items_center().gap(px(SPACING[2])).min_w_0()
}

pub(in crate::views) fn above(
    label: impl Into<SharedString>,
    field: impl IntoElement,
    action: Option<AnyElement>,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(SPACING[0]))
        .min_w(px(144.))
        .flex_1()
        .child(div().text_size(px(FONT_SIZES[2])).child(label.into()))
        .child(
            control_line()
                .flex_wrap()
                .justify_end()
                .child(div().flex_1().min_w(px(144.)).child(field))
                .children(action),
        )
}

pub(in crate::views) fn beside(
    label: impl IntoElement,
    field: impl IntoElement,
    action: Option<AnyElement>,
    feedback: Option<AnyElement>,
) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .min_w_0()
        .child(
            control_line()
                .child(div().w(px(62.)).flex_shrink_0().child(label))
                .child(div().flex_1().min_w_0().child(field))
                .children(action),
        )
        .children(feedback.map(|message| div().pl(px(62. + SPACING[2])).child(message)))
}
