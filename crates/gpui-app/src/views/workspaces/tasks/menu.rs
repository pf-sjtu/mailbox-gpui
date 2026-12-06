use super::{TaskDto, WorkspacesView, task_request};
use crate::{actions::catalog::ActionId as Id, views::ui::context_menu::MenuItem};
use gpui_kit::Context;

impl WorkspacesView {
    pub(super) fn task_menu_items(
        &self,
        task: &TaskDto,
        writable: bool,
        cx: &Context<Self>,
    ) -> Vec<MenuItem> {
        let id = task.task_id.clone();
        let edit = id.clone();
        let completed = task.status == "completed";
        let action = if completed {
            Id::ReopenTask
        } else {
            Id::CompleteTask
        };
        let mut items = Vec::new();
        if let Some(message) = task.source_message_id.clone() {
            items.push(
                self.menu_item(Id::OpenTaskMail, self.idle(), cx, move |this, w, cx| {
                    this.open_mail(message.clone(), w, cx);
                }),
            );
        }
        items.push(self.menu_item(action, writable, cx, move |this, w, cx| {
            if let Some(task) = this.tasks.rows.iter().find(|task| task.task_id == id) {
                this.toggle_task(id.clone(), task.status == "completed", w, cx);
            }
        }));
        items.push(
            self.menu_item(Id::EditTask, writable, cx, move |this, w, cx| {
                if let Some(task) = this.tasks.rows.iter().find(|task| task.task_id == edit) {
                    this.edit_task(Some(task_request(task)), w, cx);
                }
            }),
        );
        items
    }
}
