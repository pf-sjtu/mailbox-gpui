//! 列表的加载分支与无内容模板。失败和空态必须经同一次判定。
//! 错误说明应交代影响范围和缓存可用性。原始诊断通过独立操作展开。

use crate::theme::{FONT_SIZES, MailboxTheme, SPACING};
use gpui_kit::{AnyElement, Div, FontWeight, ParentElement, SharedString, Styled, div, px, rgb};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::views) enum ListState {
    Content,
    Failed,
    Loading,
    Empty,
}

impl ListState {
    pub(in crate::views) fn from_load(has_rows: bool, pending: bool, failed: bool) -> Self {
        match (has_rows, pending, failed) {
            (true, _, _) => Self::Content,
            (false, _, true) => Self::Failed,
            (false, true, false) => Self::Loading,
            (false, false, false) => Self::Empty,
        }
    }
}

pub(in crate::views) fn empty(
    title: impl Into<SharedString>,
    reason: impl Into<SharedString>,
    action: AnyElement,
    theme: MailboxTheme,
) -> Div {
    state(title, reason, [action], theme.foreground, theme)
}

pub(in crate::views) fn failure(
    title: impl Into<SharedString>,
    scope: impl Into<SharedString>,
    actions: impl IntoIterator<Item = AnyElement>,
    theme: MailboxTheme,
) -> Div {
    state(title, scope, actions, theme.danger, theme)
}

fn state(
    title: impl Into<SharedString>,
    detail: impl Into<SharedString>,
    actions: impl IntoIterator<Item = AnyElement>,
    color: u32,
    theme: MailboxTheme,
) -> Div {
    div()
        .p(px(SPACING[4]))
        .flex()
        .flex_col()
        .items_start()
        .gap(px(SPACING[1]))
        .min_w_0()
        .whitespace_normal()
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(color))
                .child(title.into()),
        )
        .child(
            div()
                .text_size(px(FONT_SIZES[2]))
                .text_color(rgb(theme.muted))
                .child(detail.into()),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(SPACING[2]))
                .children(actions),
        )
}
