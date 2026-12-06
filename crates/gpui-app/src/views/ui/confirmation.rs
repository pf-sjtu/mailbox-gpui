//! 通用确认框。详情应写明动作、目标、范围和数量，提交按钮使用具体动作名称。
//! 打开时交给 `FocusCycle` 记录触发焦点。取消、Esc 和成功确认均经同一路径关闭。
//! 底栏与滚动详情为兄弟元素。Agent 可在取消和确认之间保留保存草稿。

use super::{danger, primary};
use crate::{
    actions::{CONFIRMATION_FOCUS_CONTEXT, NextConfirmationFocus, PrevConfirmationFocus},
    theme::{MailboxTheme, SPACING},
};
use gpui_kit::{
    App, Div, FocusHandle, InteractiveElement, SharedString, Stateful, Styled, Window, div, px, rgb,
};

pub(in crate::views) struct FocusCycle {
    pub cancel: FocusHandle,
    pub submit: FocusHandle,
    origin: Option<FocusHandle>,
}

impl FocusCycle {
    pub(in crate::views) fn new(cancel: FocusHandle, submit: FocusHandle) -> Self {
        Self {
            cancel,
            submit,
            origin: None,
        }
    }

    pub(in crate::views) fn remember(&mut self, window: &Window, cx: &App) {
        self.remember_trigger(window.focused(cx));
    }

    pub(in crate::views) fn remember_trigger(&mut self, focus: Option<FocusHandle>) {
        self.origin = focus;
    }

    pub(in crate::views) fn restore(
        &mut self,
        fallback: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.origin
            .take()
            .as_ref()
            .unwrap_or(fallback)
            .focus(window, cx);
    }

    pub(in crate::views) fn clear(&mut self) {
        self.origin = None;
    }
}

pub(in crate::views) fn tab_scope(card: Stateful<Div>, order: Vec<FocusHandle>) -> Stateful<Div> {
    let order: std::rc::Rc<[FocusHandle]> = order.into();
    let next = order.clone();
    card.key_context(CONFIRMATION_FOCUS_CONTEXT)
        .on_action(move |_: &NextConfirmationFocus, window, cx| {
            cycle_tab(&next, false, window, cx);
        })
        .on_action(move |_: &PrevConfirmationFocus, window, cx| {
            cycle_tab(&order, true, window, cx);
        })
}

fn cycle_tab(order: &[FocusHandle], backwards: bool, window: &mut Window, cx: &mut App) {
    let Some(current) = order.iter().position(|focus| focus.is_focused(window)) else {
        return;
    };
    let step = if backwards { order.len() - 1 } else { 1 };
    order[(current + step) % order.len()].focus(window, cx);
    window.prevent_default();
    cx.stop_propagation();
}

pub(in crate::views) fn submit(
    id: &'static str,
    label: impl Into<SharedString>,
    destructive: bool,
    theme: MailboxTheme,
) -> Stateful<Div> {
    if destructive {
        danger(id, label, theme)
    } else {
        primary(id, label, theme)
    }
}

pub(in crate::views) fn footer(theme: MailboxTheme) -> Div {
    div()
        .flex()
        .flex_wrap()
        .flex_shrink_0()
        .items_center()
        .justify_end()
        .gap(px(SPACING[2]))
        .border_t_1()
        .border_color(rgb(theme.border_soft))
        .p(px(SPACING[3]))
}
