//! 列表前台请求的耗时与取消。
use super::{Shell, view_state};
use crate::{theme::SPACING, views::ui::feedback};
use gpui_kit::{Context, Div, IntoElement, ParentElement, Styled, Window, div, px};
use std::time::Duration;

const WAIT_NOTICE: Duration = Duration::from_secs(3);

impl Shell {
    pub(in crate::views) fn watch_list_wait(generation: u64, window: &Window, cx: &Context<Self>) {
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |weak, cx| {
            let mut delay = WAIT_NOTICE;
            loop {
                executor.timer(delay).await;
                let active = weak
                    .update_in(cx, |this, _, cx| {
                        let active =
                            this.list_read.is_some() && this.list_generation.accepts(generation);
                        if active {
                            cx.notify();
                        }
                        active
                    })
                    .unwrap_or(false);
                if !active {
                    break;
                }
                delay = Duration::from_secs(1);
            }
        })
        .detach();
    }

    pub(super) fn mail_list_loading(&self, cx: &Context<Self>) -> Div {
        let Some(elapsed) = self
            .list_read
            .as_ref()
            .map(|(started, _)| started.elapsed())
            .filter(|elapsed| *elapsed >= WAIT_NOTICE)
        else {
            return self.list_loading(false);
        };
        let cancel = self.button(
            "cancel-mail-load",
            self.i18n.text("native.b5a.cancelMailLoad"),
            false,
            |this, _, cx| {
                if this.list_read.is_some() {
                    this.cancel_list_read();
                    this.list_cancelled = true;
                    this.list_error = None;
                    cx.notify();
                }
            },
            cx,
        );
        #[cfg(feature = "ui-harness")]
        let cancel = crate::harness::control_target("cancel-mail-load", cancel);
        div().p(px(SPACING[4])).child(feedback::long_task(
            self.i18n.text("native.b1.loadMail"),
            elapsed,
            feedback::TaskProgress::new(0, None),
            cancel.into_any_element(),
            self.theme,
        ))
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_long_mail_read(&mut self, cx: &mut Context<Self>) {
        self.cancel_list_read();
        self.list_error = None;
        self.list_cancelled = false;
        self.state.messages.clear();
        self.list_pending = true;
        let job = self.service.run(std::future::pending::<()>());
        self.list_read = Some((
            std::time::Instant::now()
                .checked_sub(Duration::from_secs(5))
                .expect("合成读取的起始时间"),
            job.abort_handle(),
        ));
        cx.notify();
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_mail_load_cancelled(&self) -> bool {
        self.list_cancelled && !self.list_pending && self.list_read.is_none()
    }

    pub(super) fn cancelled_list_notice(&self, cx: &Context<Self>) -> Div {
        view_state::failure(
            self.i18n.text("native.b5a.mailLoadCancelled"),
            self.i18n.text(if self.state.messages.is_empty() {
                "native.b1.listUnavailable"
            } else {
                "native.b1.listPartial"
            }),
            [self
                .button(
                    "retry-cancelled-mail-load",
                    self.i18n.text("nav.smartFolderRetry"),
                    false,
                    |this, window, cx| this.refresh_data(super::Refresh::Merge, window, cx),
                    cx,
                )
                .into_any_element()],
            self.theme,
        )
    }
}
