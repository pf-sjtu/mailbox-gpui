//! 将 AI 清理键位绑定到队列焦点。

use crate::actions::{
    AI_CLEANUP_CONTEXT, CleanupKeep, CleanupSkip, CleanupTrash, CleanupUndo, bind_cleanup_shortcuts,
};
use gpui_kit::{App, Context, Div, InteractiveElement, Stateful, Window};

use super::{WorkspaceRoute, WorkspacesView};

pub(super) fn bind(cx: &mut App) {
    bind_cleanup_shortcuts(cx);
}

impl WorkspacesView {
    fn cleanup_keys_active(&self) -> bool {
        self.route == WorkspaceRoute::AiCenter
            && self.ai.show_cleanup
            && self.dialog.is_none()
            && !self.snapshot.locked
    }

    pub(in crate::views) fn cleanup_shortcuts_focused(&self, window: &Window, cx: &App) -> bool {
        self.cleanup_keys_active() && self.focus.contains_focused(window, cx)
    }

    #[cfg(feature = "ui-harness")]
    pub(in crate::views) fn harness_b4_focus_cleanup(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ai.show_cleanup = true;
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn with_cleanup_keys(
        &self,
        root: Stateful<Div>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        if self.cleanup_keys_active() {
            root.key_context(AI_CLEANUP_CONTEXT)
                .on_action(cx.listener(|this, _: &CleanupTrash, w, cx| {
                    this.run_cleanup_key(Self::delete_one_candidate, w, cx);
                }))
                .on_action(cx.listener(|this, _: &CleanupKeep, w, cx| {
                    this.run_cleanup_key(Self::keep_candidate, w, cx);
                }))
                .on_action(cx.listener(|this, _: &CleanupSkip, w, cx| {
                    this.run_cleanup_key(Self::skip_candidate, w, cx);
                }))
                .on_action(cx.listener(|this, _: &CleanupUndo, w, cx| {
                    this.run_cleanup_key(Self::undo_candidate, w, cx);
                }))
        } else {
            root
        }
    }

    fn run_cleanup_key(
        &mut self,
        action: fn(&mut Self, &mut Window, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.idle() && self.cleanup_keys_active() && self.focus.is_focused(window) {
            action(self, window, cx);
        }
    }
}
