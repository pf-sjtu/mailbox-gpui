//! 待办列表、状态切换以及源邮件定位。

mod render;

use chrono::{Local, NaiveDateTime, TimeZone};
use gpui_kit::{Context, Window};
use mailbox_service::{
    dtos::{
        TaskCompleteRequestDto, TaskDto, TaskIdRequestDto, TaskListRequestDto, TaskUpsertRequestDto,
    },
    task::{task_complete, task_list, task_reopen, task_upsert},
};

use super::{
    WorkspacesView,
    logic::TaskFilter,
    widgets::{FieldSpec, optional},
};

#[derive(Default)]
pub(super) struct Tasks {
    account: Option<String>,
    filter: TaskFilter,
    rows: Vec<TaskDto>,
}

mod menu;

impl WorkspacesView {
    pub(super) fn select_task_account(&mut self, account: String) {
        if self.tasks.account.as_ref() != Some(&account) {
            self.tasks = Tasks {
                account: Some(account),
                filter: self.tasks.filter,
                ..Tasks::default()
            };
        }
    }

    pub(super) fn load_tasks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account(self.tasks.account.as_deref()) else {
            return;
        };
        let id = account.account_id.clone();
        self.select_task_account(id.clone());
        self.read_blocking(
            move || {
                task_list(TaskListRequestDto {
                    account_id: id,
                    include_completed: Some(true),
                })
            },
            |this, rows, _, _| this.tasks.rows = rows,
            window,
            cx,
        );
    }

    fn save_task(
        &mut self,
        request: TaskUpsertRequestDto,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.account_write(&request.account_id) {
            return;
        }
        self.blocking(
            move || task_upsert(request),
            |this, _, w, cx| {
                this.done(this.text("已保存待办", "Task saved"), w, cx);
                this.load_tasks(w, cx);
            },
            window,
            cx,
        );
    }

    fn edit_task(
        &mut self,
        existing: Option<TaskUpsertRequestDto>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(account) = self.account(self.tasks.account.as_deref()) else {
            return;
        };
        let account_id = account.account_id.clone();
        let request = existing.unwrap_or_else(|| TaskUpsertRequestDto {
            account_id,
            task_id: None,
            title: String::new(),
            description: None,
            due_at_epoch_secs: None,
            reminder_at_epoch_secs: None,
            priority: "normal".to_owned(),
            status: None,
            completed_at_epoch_secs: None,
            source_account_id: None,
            source_message_id: None,
        });
        let date = request
            .due_at_epoch_secs
            .and_then(|seconds| Local.timestamp_opt(seconds, 0).single())
            .map_or_else(String::new, |date| {
                date.format("%Y-%m-%d %H:%M").to_string()
            });
        let priorities = [
            ("low", self.snapshot.i18n.text("tasks.low")),
            ("normal", self.snapshot.i18n.text("tasks.normal")),
            ("high", self.snapshot.i18n.text("tasks.high")),
        ];
        let fields = vec![
            FieldSpec::line(self.text("标题", "Title"), &request.title),
            FieldSpec::choice(
                self.snapshot.i18n.text("tasks.priority"),
                &request.priority,
                &priorities,
            ),
            FieldSpec::date_time(self.snapshot.i18n.text("native.b3.deadlineLocalTime"), date),
            FieldSpec::area(
                self.text("备注", "Notes"),
                request.description.as_deref().unwrap_or_default(),
            ),
        ];
        self.form(
            if request.task_id.is_some() {
                self.text("编辑待办", "Edit task")
            } else {
                self.text("新建待办", "New task")
            },
            "",
            self.text("保存", "Save"),
            fields,
            move |this, fields, w, cx| {
                let Some(title) = optional(&fields[0]) else {
                    this.tell(this.text("请输入标题", "Enter a title"), true, cx);
                    return;
                };
                let priority = fields[1].clone();
                let due = optional(&fields[2]).map(|date| {
                    NaiveDateTime::parse_from_str(&date, "%Y-%m-%d %H:%M")
                        .ok()
                        .and_then(|date| Local.from_local_datetime(&date).single())
                        .map(|date| date.timestamp())
                });
                if due == Some(None) {
                    this.tell(
                        this.text(
                            "截止时间无效或在本地时区有歧义",
                            "Invalid or ambiguous local deadline",
                        ),
                        true,
                        cx,
                    );
                    return;
                }
                let saved = TaskUpsertRequestDto {
                    account_id: request.account_id.clone(),
                    task_id: request.task_id.clone(),
                    title,
                    description: optional(&fields[3]),
                    due_at_epoch_secs: due.flatten(),
                    priority,
                    reminder_at_epoch_secs: request.reminder_at_epoch_secs,
                    status: request.status.clone(),
                    completed_at_epoch_secs: request.completed_at_epoch_secs,
                    source_account_id: request.source_account_id.clone(),
                    source_message_id: request.source_message_id.clone(),
                };
                this.save_task(saved, w, cx);
            },
            window,
            cx,
        );
    }

    fn toggle_task(
        &mut self,
        id: String,
        completed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(task) = self
            .tasks
            .rows
            .iter()
            .find(|task| task.task_id == id && self.account_write(&task.account_id))
        else {
            return;
        };
        let undo_id = id.clone();
        let undo_account = task.account_id.clone();
        let before = task.completed_at_epoch_secs;
        self.blocking(
            move || {
                if completed {
                    task_reopen(TaskIdRequestDto { task_id: id })
                } else {
                    task_complete(TaskCompleteRequestDto {
                        task_id: id,
                        completed_at_epoch_secs: Local::now().timestamp(),
                    })
                }
            },
            move |this, (), w, cx| {
                this.tell_undo(
                    this.text("待办状态已更新", "Task status updated"),
                    move |this, w, cx| {
                        if !this.account_write(&undo_account) {
                            return;
                        }
                        let id = undo_id.clone();
                        this.blocking(
                            move || {
                                if completed {
                                    task_complete(TaskCompleteRequestDto {
                                        task_id: id,
                                        completed_at_epoch_secs: before
                                            .unwrap_or_else(|| Local::now().timestamp()),
                                    })
                                } else {
                                    task_reopen(TaskIdRequestDto { task_id: id })
                                }
                            },
                            |this, (), w, cx| {
                                this.tell(
                                    this.snapshot.i18n.text("native.b3.taskStatusChangeUndone"),
                                    false,
                                    cx,
                                );
                                this.load_tasks(w, cx);
                            },
                            w,
                            cx,
                        );
                    },
                    w,
                    cx,
                );
                this.load_tasks(w, cx);
            },
            window,
            cx,
        );
    }
}

fn task_request(task: &TaskDto) -> TaskUpsertRequestDto {
    TaskUpsertRequestDto {
        account_id: task.account_id.clone(),
        task_id: Some(task.task_id.clone()),
        title: task.title.clone(),
        description: task.description.clone(),
        due_at_epoch_secs: task.due_at_epoch_secs,
        reminder_at_epoch_secs: task.reminder_at_epoch_secs,
        priority: task.priority.clone(),
        status: Some(task.status.clone()),
        completed_at_epoch_secs: task.completed_at_epoch_secs,
        source_account_id: task.source_account_id.clone(),
        source_message_id: task.source_message_id.clone(),
    }
}
