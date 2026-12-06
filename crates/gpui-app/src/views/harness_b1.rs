//! B1 的隔离夹具，从真实视图入口触发。

use super::{operations::Undo, overlays::Overlay, shell::Shell};
use gpui_kit::{App, Context, Pixels, Window};

impl Shell {
    pub(crate) fn harness_b1_recipient(
        &self,
        value: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composer
            .to
            .update(cx, |input, cx| input.set_value(value, window, cx));
        cx.notify();
    }

    pub(crate) fn harness_b1_reveal_field(&self, center: Pixels, window: &mut Window, cx: &App) {
        self.settings_view
            .read(cx)
            .harness_reveal_field_row(center, window);
    }

    pub(crate) fn harness_b1_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = "insulated-fixture-link/".repeat(30);
        let url = url::Url::parse(&format!("https://example.invalid/{path}")).expect("fixture URL");
        self.show_overlay(
            Overlay::Link(crate::html_view::Link::External(url)),
            window,
            cx,
        );
    }

    pub(crate) fn harness_b1_cancel_focused(&self, window: &Window) -> bool {
        self.overlay.is_some() && self.overlay_focus.cancel.is_focused(window)
    }

    pub(crate) fn harness_b1_dialog_closed(&self) -> bool {
        self.overlay.is_none()
    }

    pub(crate) fn harness_b1_details_focused(&self, window: &Window) -> bool {
        self.overlay_scroll_focus.is_focused(window)
    }

    pub(crate) fn harness_b1_toast(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(row) = self.state.messages.first() {
            self.set_feedback(
                super::tr(self.i18n, "已标为已读", "Marked as read").to_owned(),
                Vec::new(),
                vec![Undo::Read(row.message_id.clone(), false)],
                window,
                cx,
            );
        }
    }
}
