use super::{SettingEntry, SettingsTab, SettingsView};
use gpui_kit::{
    Context, Div, FocusHandle, Focusable, InteractiveElement, ParentElement, Stateful, Styled,
    Window, canvas, point, px,
};

impl SettingsView {
    pub(in crate::views) fn focus_setting(
        &mut self,
        entry: &'static SettingEntry,
        account: Option<String>,
        identity: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.scoped_account = account;
        self.scoped_identity = identity;
        if entry.tab == SettingsTab::Signatures {
            self.select_scoped_signature(window, cx);
        }
        if entry.anchor.starts_with("jev-") {
            self.expanded.insert("ai-jev");
        }
        if matches!(
            entry.anchor,
            "llm-max" | "llm-temp" | "llm-timeout" | "llm-chars"
        ) {
            self.expanded.insert("ai-performance");
        }
        self.target = Some(entry.anchor);
        cx.notify();
    }

    // 在实际布局完成后定位。配置异步加载期间，目标保留到对应控件首次渲染。
    fn target_marker(
        &self,
        id: &'static str,
        focus: FocusHandle,
        cx: &Context<Self>,
    ) -> impl gpui_kit::IntoElement + use<> {
        let weak = cx.weak_entity();
        let scroll = self.page_scroll.clone();
        canvas(
            move |bounds, window, _| {
                let laid_out_offset = scroll.offset().y;
                window.on_next_frame(move |window, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        if this.target != Some(id) || this.snapshot.locked {
                            return;
                        }
                        let viewport = scroll.bounds();
                        if viewport.size.height <= px(0.) || bounds.size.height <= px(0.) {
                            return;
                        }
                        let center = bounds.origin.y + bounds.size.height / 2.;
                        let destination =
                            (laid_out_offset + viewport.origin.y + viewport.size.height * 0.42
                                - center)
                                .clamp(-scroll.max_offset().y, px(0.));
                        if (destination - laid_out_offset).abs() > px(1.) {
                            scroll.set_offset(point(px(0.), destination));
                            cx.notify();
                            window.refresh();
                            return;
                        }
                        focus.focus(window, cx);
                        this.target = None;
                        window.refresh();
                    });
                });
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0()
    }

    pub(super) fn anchor_input(
        &self,
        row: Div,
        id: &'static str,
        focus: FocusHandle,
        cx: &Context<Self>,
    ) -> Div {
        if self.target == Some(id) {
            row.relative().child(self.target_marker(id, focus, cx))
        } else {
            row
        }
    }

    pub(super) fn anchor_control(
        &self,
        ctl: Stateful<Div>,
        id: &'static str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let Some(focus) = self.anchors.get(id) else {
            return ctl;
        };
        let ctl = ctl.track_focus(focus).tab_stop(true);
        if self.target == Some(id) {
            ctl.relative()
                .child(self.target_marker(id, focus.clone(), cx))
        } else {
            ctl
        }
    }

    pub(super) fn input_handle(&self, id: &'static str, cx: &Context<Self>) -> FocusHandle {
        self.fields[id].focus_handle(cx)
    }
}
