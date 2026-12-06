//! 当前清理候选的上下文菜单和键位文案。
use super::{Resolution, WorkspacesView};
use crate::{actions::catalog::ActionId as Id, views::ui::context_menu::MenuItem};
use gpui_kit::{Context, Window};

type CleanupAction = fn(&mut WorkspacesView, &mut Window, &mut Context<WorkspacesView>);

impl WorkspacesView {
    pub(super) fn cleanup_shortcut_label(&self, id: Id) -> String {
        let action = id.spec();
        format!("{} · {}", action.label(self.snapshot.i18n), action.keys())
    }

    pub(super) fn can_undo_cleanup(&self) -> bool {
        self.cleanup_undo_reason().is_none()
    }

    pub(super) fn cleanup_undo_reason(&self) -> Option<&'static str> {
        let Some(undo) = self.ai.cleanup.undo.last() else {
            return Some(self.text("没有可撤销的清理操作", "There is no cleanup action to undo"));
        };
        (!self.idle()
            || (!matches!(undo.action, Resolution::Skipped)
                && !self.account_write(&undo.row.message.account_id)))
        .then(|| self.action_blocked_reason())
    }

    pub(super) fn current_cleanup_menu(
        &self,
        message_id: &str,
        writable: bool,
        cx: &Context<Self>,
    ) -> Vec<MenuItem> {
        let entries: [(Id, bool, CleanupAction); 4] = [
            (Id::CleanupKeep, writable, Self::keep_candidate),
            (Id::CleanupSkip, self.idle(), Self::skip_candidate),
            (
                Id::CleanupUndo,
                self.can_undo_cleanup(),
                Self::undo_candidate,
            ),
            (Id::CleanupTrash, writable, Self::delete_one_candidate),
        ];
        entries
            .into_iter()
            .map(|(id, enabled, action)| {
                let target = message_id.to_owned();
                let reason = if id == Id::CleanupUndo {
                    self.cleanup_undo_reason()
                } else {
                    (!enabled).then(|| self.action_blocked_reason())
                };
                self.menu_item_with_reason(id, reason, cx, move |this, w, cx| {
                    if id == Id::CleanupUndo
                        || this
                            .ai
                            .cleanup
                            .rows
                            .first()
                            .is_some_and(|row| row.message.message_id == target)
                    {
                        action(this, w, cx);
                    }
                })
            })
            .collect()
    }
}
