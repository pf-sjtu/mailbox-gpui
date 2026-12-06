use super::{
    SettingsView,
    widgets::{TaskKind, column, row},
};
use gpui_kit::{Context, Div, IntoElement, ParentElement, Window};
use mailbox_service::{
    runtime::{Worker, runtime_snapshot},
    tray::{AutostartSetRequestDto, autostart_set, autostart_status},
};

impl SettingsView {
    pub(super) fn load_autostart(&mut self, window: &Window, cx: &Context<Self>) {
        self.run(
            "startup-load",
            TaskKind::Read,
            async { autostart_status().await.map_err(|error| error.to_string()) },
            window,
            cx,
            |this, value, _, _| this.form.sync.autostart = Some(value),
        );
    }

    pub(super) fn load_runtime(&mut self, window: &Window, cx: &Context<Self>) {
        self.blocking(
            "runtime",
            TaskKind::Read,
            || runtime_snapshot().map_err(|error| error.to_string()),
            window,
            cx,
            |this, value, _, _| this.form.sync.runtime = Some(value),
        );
    }

    pub(super) fn poll_runtime(&mut self, window: &Window, cx: &Context<Self>) {
        if self.form.sync.runtime.is_none()
            || self.busy("runtime")
            || matches!(
                self.jobs.get("runtime-poll"),
                Some(super::widgets::Job::Failed(_))
            )
        {
            return;
        }
        self.run(
            "runtime-poll",
            TaskKind::Read,
            async {
                tokio::time::sleep(std::time::Duration::from_secs(4)).await;
                tokio::task::spawn_blocking(|| {
                    runtime_snapshot().map_err(|error| error.to_string())
                })
                .await
                .map_err(|error| error.to_string())?
            },
            window,
            cx,
            |this, state, _, _| this.form.sync.runtime = Some(state),
        );
    }

    pub(super) fn startup_controls(&self, cx: &Context<Self>) -> Div {
        let Some(status) = &self.form.sync.autostart else {
            return self.unavailable(
                "startup-load",
                self.button(
                    "startup-retry",
                    self.local("重试读取", "Retry loading"),
                    false,
                    |this, window, cx| this.load_autostart(window, cx),
                    cx,
                ),
            );
        };
        let mut controls = column().child(self.hint(if status.enabled {
            self.local("已登记", "Registered")
        } else {
            self.local("未登记当前版本", "Current version is unregistered")
        }));
        let mut details = column();
        for entry in &status.entries {
            let state = if !entry.owned {
                self.local("外部登记", "External registration")
            } else if entry.current {
                self.local("当前路径", "Current path")
            } else {
                self.local("旧路径", "Previous path")
            };
            details = details.child(self.hint(format!(
                "{state} · {} · {} · {}",
                entry.name,
                entry.source,
                entry.path.as_deref().unwrap_or("—")
            )));
        }
        if status.task_scan_incomplete {
            controls = controls.child(
                self.hint(self.local("计划任务扫描不完整", "Scheduled task scan is incomplete")),
            );
        }
        if !status.can_enable {
            controls = controls.child(self.hint(self.local(
                "检测到外部冲突，当前登记受限。",
                "An external registration prevents enabling startup.",
            )));
        }
        let mut actions = row();
        if status.enabled || status.can_enable {
            let enable = !status.enabled;
            actions = actions.child(self.toggle(
                "startup-toggle",
                self.local("开机启动", "Launch at sign-in"),
                status.enabled,
                move |this, window, cx| this.set_autostart(enable, window, cx),
                cx,
            ));
        }
        if status.repair_available {
            actions = actions.child(self.button(
                "startup-repair",
                self.local("修复并去重", "Repair registration"),
                false,
                |this, window, cx| this.set_autostart(true, window, cx),
                cx,
            ));
        }
        let details = self.expanded.contains("startup-details").then_some(details);
        controls.child(actions).child(self.collapsible(
            "startup-details",
            self.local("登记详情", "Registration details"),
            details,
            cx,
        ))
    }

    fn set_autostart(&mut self, enabled: bool, window: &Window, cx: &Context<Self>) {
        self.run(
            "startup-save",
            TaskKind::Save,
            async move {
                autostart_set(AutostartSetRequestDto { enabled })
                    .await
                    .map_err(|error| error.to_string())?;
                autostart_status().await.map_err(|error| error.to_string())
            },
            window,
            cx,
            |this, value, _, _| this.form.sync.autostart = Some(value),
        );
    }

    pub(super) fn runtime_controls(&self, cx: &Context<Self>) -> Div {
        let mut controls = column();
        if let Some(super::widgets::Job::Failed(error)) = self.jobs.get("runtime") {
            let retry = self.button(
                "runtime-refresh",
                self.local("重试", "Retry"),
                false,
                |this, window, cx| this.load_runtime(window, cx),
                cx,
            );
            let details = self
                .expanded
                .contains("runtime-details")
                .then(|| self.hint(error.clone()));
            let toggle = self.collapsible(
                "runtime-details",
                self.local("诊断详情", "Diagnostic details"),
                details,
                cx,
            );
            return crate::views::ui::view_state::failure(
                self.local("后台运行状态未能读取", "Could not read background activity"),
                self.local("暂时无法查看后台任务和连接。已下载的邮件仍可阅读。", "Worker and connection details are temporarily unavailable. Downloaded mail remains readable."),
                [retry.into_any_element(), toggle.into_any_element()],
                self.snapshot.theme,
            );
        }
        if let Some(snapshot) = &self.form.sync.runtime {
            controls = controls.child(self.hint(format!(
                "{} {} / {} · {} {} · {} {}",
                self.local("连接", "Connections"),
                snapshot.active_connections,
                snapshot.background_connection_capacity,
                self.local("排队", "Queued"),
                snapshot.queue_depth,
                self.local("同步任务记录", "Sync runs"),
                snapshot.runs.len()
            )));
            for worker in &snapshot.worker_activity {
                let title = match worker.worker {
                    Worker::Scheduler => self.local("自动同步", "Sync scheduler"),
                    Worker::Notifications => self.local("通知", "Notifications"),
                    Worker::Outbox => self.local("发件队列", "Outbox"),
                    Worker::ScheduledSend => self.local("定时发送", "Scheduled send"),
                    Worker::Snooze => self.local("提醒恢复", "Snoozed mail"),
                    Worker::Maintenance => self.local("存储维护", "Storage maintenance"),
                    Worker::Triage => self.local("AI 分诊", "AI triage"),
                };
                controls = controls.child(self.hint(format!(
                    "{title} · {} {} · {} {}",
                    self.local("完成轮次", "Completed rounds"),
                    worker.totals.completed_rounds,
                    self.local("失败轮次", "Failed rounds"),
                    worker.totals.failed_rounds
                )));
            }
        }
        controls.child(row().child(self.button(
            "runtime-refresh",
            self.local("刷新运行状态", "Refresh activity"),
            false,
            |this, window, cx| this.load_runtime(window, cx),
            cx,
        )))
    }
}
