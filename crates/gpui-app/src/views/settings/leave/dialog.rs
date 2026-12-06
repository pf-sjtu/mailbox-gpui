use super::{SettingsView, confirmation};
use crate::theme::{FONT_SIZES, RADII, SPACING};
use gpui_kit::{
    Context, Div, InteractiveElement, ParentElement, Role, StatefulInteractiveElement, Styled,
    Window, div, prelude::FluentBuilder as _, px, rgb,
};
impl SettingsView {
    pub(in crate::views::settings) fn leave_dialog(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        self.leave.pending.as_ref()?;
        let theme = self.snapshot.theme;
        let title = self.local("保存设置改动？", "Save settings changes?");
        let card = div()
            .id("settings-leave-dialog")
            .role(Role::Dialog)
            .aria_label(title)
            .on_action(
                cx.listener(|this, _: &crate::actions::DismissOverlay, window, cx| {
                    this.cancel_leave(window, cx);
                    cx.stop_propagation();
                }),
            )
            .on_key_down(
                cx.listener(|this, event: &gpui_kit::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        this.cancel_leave(window, cx);
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                }),
            )
            .w_full()
            .max_w(px(420.))
            .bg(rgb(theme.surface_raised))
            .border_1()
            .border_color(rgb(theme.border))
            .rounded(px(RADII[2]))
            .shadow_lg()
            .child(
                div()
                    .p(px(SPACING[4]))
                    .child(div().text_size(px(FONT_SIZES[5])).child(title))
                    .child(self.hint(self.local(
                        "离开前可以保存改动，或放弃本次编辑。",
                        "Save or discard your edits before leaving.",
                    )))
                    .when(self.leave.saving, |end| {
                        end.child(self.hint(self.local("保存中…", "Saving…")))
                    }),
            )
            .child(self.leave_footer(window, cx));
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .items_center()
                .p(px(SPACING[3]))
                .bg(rgb(theme.background).opacity(0.58))
                .child(confirmation::tab_scope(
                    card,
                    vec![
                        self.leave.focus.cancel.clone(),
                        self.leave.discard.clone(),
                        self.leave.focus.submit.clone(),
                    ],
                )),
        )
    }
    fn leave_footer(&self, window: &Window, cx: &Context<Self>) -> Div {
        let theme = self.snapshot.theme;
        let cancel = self
            .button(
                "settings-leave-cancel",
                self.local("取消", "Cancel"),
                false,
                Self::cancel_leave,
                cx,
            )
            .track_focus(&self.leave.focus.cancel)
            .when(self.leave.focus.cancel.is_focused(window), |button| {
                button.border_color(rgb(theme.ring))
            });
        let discard = self
            .button(
                "settings-leave-discard",
                self.local("放弃", "Discard"),
                false,
                Self::discard_before_leave,
                cx,
            )
            .track_focus(&self.leave.discard);
        let submit = Self::on_control(
            confirmation::submit(
                "settings-leave-save",
                self.local("保存", "Save"),
                false,
                theme,
            )
            .track_focus(&self.leave.focus.submit),
            |this, window, cx| {
                if !this.leave.saving {
                    this.start_save_before_leave(window, cx);
                }
            },
            cx,
        );
        confirmation::footer(theme)
            .child(cancel)
            .child(discard)
            .child(submit)
    }
}
