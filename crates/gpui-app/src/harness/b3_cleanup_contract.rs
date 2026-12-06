//! 隔离 harness 中的清理执行断言。
use super::{Context, Window, WorkspacesView};
impl WorkspacesView {
    pub(in crate::views) fn contract_idle(&self) -> bool {
        self.idle()
    }

    pub(in crate::views) fn contract_load_cleanup(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ai.show_cleanup = true;
        self.ai.cleanup.threshold = 3;
        self.load_cleanup(w, cx);
    }

    pub(in crate::views) fn contract_cleanup_counts(&self, rows: usize, actions: usize) -> bool {
        self.idle() && self.ai.cleanup.rows.len() == rows && self.ai.cleanup.undo.len() == actions
    }

    pub(in crate::views) fn contract_skip_cleanup(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.skip_candidate(w, cx);
    }

    pub(in crate::views) fn contract_keep_cleanup(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.keep_candidate(w, cx);
    }

    pub(in crate::views) fn contract_undo_cleanup(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.undo_candidate(w, cx);
    }
}
