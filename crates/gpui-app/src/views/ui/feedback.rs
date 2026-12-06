//! 用就地状态呈现可恢复的信息、提醒和错误。短时完成用 toast，可在动作区放撤销。
//! 由调用方按真实来源合并事件并管理有效期。长任务只在可知总量时显示百分比。

use crate::theme::{FONT_SIZES, MailboxTheme, RADII, SPACING};
use gpui_kit::{AnyElement, Div, IntoElement, ParentElement, SharedString, Styled, div, px, rgb};
use std::time::Duration;

#[derive(Clone, Copy)]
pub(in crate::views) enum Tone {
    Info,
    Warn,
    Error,
}

pub(in crate::views) fn inline(
    tone: Tone,
    text: impl Into<SharedString>,
    theme: MailboxTheme,
) -> Div {
    let color = match tone {
        Tone::Info => theme.info,
        Tone::Warn => theme.warning,
        Tone::Error => theme.danger,
    };
    div()
        .min_w_0()
        .whitespace_normal()
        .text_size(px(FONT_SIZES[1]))
        .text_color(rgb(color))
        .child(text.into())
}

pub(in crate::views) fn toast(
    message: impl IntoElement,
    actions: impl IntoIterator<Item = AnyElement>,
    theme: MailboxTheme,
) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(SPACING[2]))
        .px(px(SPACING[3]))
        .py(px(SPACING[1]))
        .min_h(px(32.))
        .border_b_1()
        .border_color(rgb(theme.border_soft))
        .bg(rgb(theme.surface_raised))
        .child(div().flex_1().min_w(px(112.)).child(message))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(SPACING[1]))
                .children(actions),
        )
}

#[derive(Clone, Copy)]
pub(in crate::views) struct TaskProgress {
    completed: u64,
    total: Option<u64>,
}

impl TaskProgress {
    pub(in crate::views) const fn new(completed: u64, total: Option<u64>) -> Self {
        Self { completed, total }
    }

    pub(in crate::views) fn percent(self) -> Option<u8> {
        let total = self.total.filter(|total| *total > 0)?;
        u8::try_from(u128::from(self.completed.min(total)) * 100 / u128::from(total)).ok()
    }
}

pub(in crate::views) fn long_task(
    title: &str,
    elapsed: Duration,
    progress: TaskProgress,
    cancel: AnyElement,
    theme: MailboxTheme,
) -> Div {
    let seconds = elapsed.as_secs();
    let time = format!("{:02}:{:02}", seconds / 60, seconds % 60);
    let text = progress.percent().map_or_else(
        || format!("{title} · {time}"),
        |percent| format!("{title} · {time} · {percent}%"),
    );
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(SPACING[2]))
        .rounded(px(RADII[0]))
        .child(inline(Tone::Info, text, theme))
        .child(cancel)
}
