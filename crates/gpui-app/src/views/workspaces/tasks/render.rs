//! 待办筛选、空态和行级操作。
use super::{WorkspacesView, task_request};
use crate::views::{
    ui::{self, state_control, view_state},
    workspaces::{
        logic::{TaskFilter, matches_task},
        row_target::{self, ToolObject, ToolRowScope, ToolTarget},
        widgets::{column, row},
    },
};
use chrono::{Local, TimeZone};
use gpui_kit::{
    Context, Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div,
};
use mailbox_service::dtos::TaskDto;

impl WorkspacesView {
    #[expect(
        clippy::too_many_lines,
        reason = "视图按阅读顺序声明控件、状态和对应动作"
    )]
    pub(in crate::views::workspaces) fn render_tasks(&self, cx: &Context<Self>) -> Div {
        let writable = self
            .account(self.tasks.account.as_deref())
            .is_some_and(|a| self.account_write(&a.account_id));
        let theme = self.snapshot.theme;
        let mut filters = ui::segmented(theme)
            .id("task-status-filters")
            .role(gpui_kit::Role::RadioGroup)
            .aria_label(self.snapshot.i18n.text("native.b3.taskStatus"));
        for (index, (filter, name)) in [
            (TaskFilter::All, self.text("全部", "All")),
            (TaskFilter::Open, self.text("待办", "Open")),
            (TaskFilter::Completed, self.text("已完成", "Completed")),
        ]
        .into_iter()
        .enumerate()
        {
            filters = filters.child(
                self.on_control(
                    ui::segment(
                        ("task-filter", index),
                        name,
                        self.tasks.filter == filter,
                        theme,
                    )
                    .role(gpui_kit::Role::RadioButton)
                    .aria_toggled(if self.tasks.filter == filter {
                        gpui_kit::Toggled::True
                    } else {
                        gpui_kit::Toggled::False
                    }),
                    self.idle(),
                    move |this, _, cx| {
                        this.tasks.filter = filter;
                        cx.notify();
                    },
                    cx,
                ),
            );
        }
        let rows: Vec<_> = self
            .tasks
            .rows
            .iter()
            .filter(|task| matches_task(self.tasks.filter, &task.status))
            .map(|task| self.render_task(task, writable, cx))
            .collect();
        let new_task = || {
            self.button(
                "task-add",
                self.text("新建待办", "New task"),
                true,
                writable,
                |this, w, cx| this.edit_task(None, w, cx),
                cx,
            )
        };
        let state = self.list_state(!rows.is_empty());
        let filters_active = !self.tasks.rows.is_empty();
        let show_new_in_empty =
            state == view_state::ListState::Empty && !filters_active && writable;
        column()
            .child(
                row()
                    .child(filters)
                    .children((!show_new_in_empty).then(new_task)),
            )
            .child(self.account_controls(self.tasks.account.as_deref(), cx))
            .children(self.cached_read_failure(
                state == view_state::ListState::Content,
                self.snapshot.i18n.text("native.b3.couldntLoadTasks"),
                cx,
            ))
            .child(match state {
                view_state::ListState::Content => column().children(rows),
                view_state::ListState::Loading => {
                    self.hint(self.snapshot.i18n.text("native.b3.loadingTasks"))
                }
                view_state::ListState::Failed => self.list_failure(
                    self.snapshot.i18n.text("native.b3.couldntLoadTasks"),
                    self.snapshot
                        .i18n
                        .text("native.b3.tasksForTheSelectedAccountAreUnavailable"),
                    cx,
                ),
                view_state::ListState::Empty => {
                    let (reason, action) = if filters_active {
                        (
                            self.snapshot
                                .i18n
                                .text("native.b3.noTasksMatchTheCurrentStatus"),
                            self.button(
                                "task-show-all",
                                self.snapshot.i18n.text("native.b3.showAll"),
                                false,
                                self.idle(),
                                |this, _, cx| {
                                    this.tasks.filter = TaskFilter::All;
                                    cx.notify();
                                },
                                cx,
                            )
                            .into_any_element(),
                        )
                    } else if writable {
                        (
                            self.snapshot
                                .i18n
                                .text("native.b3.noTasksHaveBeenCreatedForThisAccount"),
                            new_task().into_any_element(),
                        )
                    } else {
                        (
                            if self.snapshot.accounts.is_empty() {
                                self.snapshot
                                    .i18n
                                    .text("native.b3.connectAnAccountToCreateTasks")
                            } else {
                                self.snapshot.i18n.text("native.b3.thisAccountIsReadOnly")
                            },
                            self.button(
                                "task-accounts",
                                self.snapshot.i18n.text("native.b3.openAccountSettings"),
                                false,
                                self.idle(),
                                |this, w, cx| {
                                    this.navigate_tool_setting(
                                        crate::views::SettingsTab::Accounts,
                                        w,
                                        cx,
                                    );
                                },
                                cx,
                            )
                            .into_any_element(),
                        )
                    };
                    view_state::empty(
                        self.snapshot.i18n.text("native.b3.noTasksHere"),
                        reason,
                        action,
                        theme,
                    )
                }
            })
    }

    #[expect(
        clippy::too_many_lines,
        reason = "视图按阅读顺序声明控件、状态和对应动作"
    )]
    fn render_task(&self, task: &TaskDto, writable: bool, cx: &Context<Self>) -> Div {
        let completed = task.status == "completed";
        let priority = match task.priority.as_str() {
            "low" => self.text("低优先级", "Low priority"),
            "high" => self.text("高优先级", "High priority"),
            _ => self.text("普通优先级", "Normal priority"),
        };
        let due = task
            .due_at_epoch_secs
            .and_then(|seconds| Local.timestamp_opt(seconds, 0).single())
            .map(|date| {
                format!(
                    "{} {}",
                    self.snapshot.i18n.date(date.date_naive()),
                    self.snapshot.i18n.time(date.time())
                )
            });
        let id = task.task_id.clone();
        let edit_id = id.clone();
        let scope = ToolRowScope::single(ToolTarget::new(
            ToolObject::Task,
            id.clone(),
            Some(task.account_id.clone()),
        ));
        let menu = self.task_menu_items(task, writable, cx);
        let anchor = self.menu_row(
            row_target::anchor(self.card(), &scope),
            &scope,
            task.title.clone(),
            menu,
        );
        div().child(
            anchor
                .child(
                    row()
                        .child(
                            self.on_control(
                                state_control::checkbox(
                                    format!("task-toggle-{id}"),
                                    format!(
                                        "{} · {}",
                                        self.snapshot.i18n.text("native.b3.completionStatus"),
                                        task.title
                                    ),
                                    completed,
                                    self.snapshot.theme,
                                )
                                .flex_shrink_0(),
                                writable,
                                {
                                    let id = id.clone();
                                    move |this, w, cx| {
                                        this.toggle_task(id.clone(), completed, w, cx);
                                    }
                                },
                                cx,
                            ),
                        )
                        .child(
                            self.heading(task.title.clone())
                                .min_w_0()
                                .flex_1()
                                .truncate(),
                        ),
                )
                .child(
                    row()
                        .child(self.hint(priority))
                        .children(due.map(|date| self.hint(date)))
                        .child(self.hint(if completed {
                            self.text("已完成", "Completed")
                        } else {
                            self.text("待办", "Open")
                        })),
                )
                .children(
                    task.description
                        .clone()
                        .map(|description| div().child(description)),
                )
                .child(
                    row()
                        .child(self.button(
                            format!("task-edit-{}", task.task_id.clone()),
                            self.text("编辑", "Edit"),
                            false,
                            writable,
                            move |this, w, cx| {
                                if let Some(task) =
                                    this.tasks.rows.iter().find(|task| task.task_id == edit_id)
                                {
                                    this.edit_task(Some(task_request(task)), w, cx);
                                }
                            },
                            cx,
                        ))
                        .children(task.source_message_id.clone().map(|id| {
                            self.button(
                                format!("task-source-{}", task.task_id),
                                self.text("查看原邮件", "Open source email"),
                                false,
                                self.idle(),
                                move |this, w, cx| this.open_mail(id.clone(), w, cx),
                                cx,
                            )
                        })),
                ),
        )
    }
}
