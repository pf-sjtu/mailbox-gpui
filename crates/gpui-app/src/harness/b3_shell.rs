//! 只在合成资料运行中安装工具页夹具。

use super::Shell;
use gpui_kit::{Context, Window};

impl Shell {
    pub(crate) fn harness_contact_tab_start(&self, w: &mut Window, cx: &mut Context<Self>) {
        self.workspaces_view
            .update(cx, |view, cx| view.harness_contact_tab_start(w, cx));
    }

    pub(crate) fn harness_contact_target(
        &self,
        group: bool,
        w: &Window,
        cx: &gpui_kit::App,
    ) -> (bool, bool) {
        self.workspaces_view
            .read(cx)
            .harness_contact_target(group, w)
    }

    pub(crate) fn harness_b3_stage(
        &mut self,
        name: &str,
        preview_message: uuid::Uuid,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if name.starts_with("b3-activity-") {
            self.settings_view
                .update(cx, |view, cx| view.harness_b3_stats(name, cx));
            return true;
        }
        if name.starts_with("b3-unsubscribe-") {
            self.settings_view
                .update(cx, |view, cx| view.harness_b3_unsubscribe(name, w, cx));
            return true;
        }
        self.workspaces_view.update(cx, |view, cx| {
            view.harness_b3_workspaces(name, preview_message, w, cx)
        })
    }
}
