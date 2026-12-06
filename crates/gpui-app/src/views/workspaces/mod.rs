//! 临时邮箱、规则、AI 分诊与清理、联系人与待办工作区实体入口。

mod ai_center;
mod ai_cleanup;
#[cfg(feature = "ui-harness")]
#[path = "../../harness/b3_workspaces.rs"]
mod b3_fixtures;
mod contacts;
mod keys;
mod logic;
pub(super) mod row_target;
mod rules;
mod rules_edit;
mod rules_sieve;
mod search;
mod tasks;
mod tempmail;
mod tempmail_global;
mod tempmail_send;
mod widgets;

mod surface;

use std::future::Future;

use super::{AccountSummary, WorkspaceRoute, shell::Shell, tr};
use crate::{i18n::I18n, state::actions_bridge::ServiceContext, theme::MailboxTheme};
use gpui_kit::component::input::InputState;
use gpui_kit::{App, ClipboardItem, Context, Entity, FocusHandle, WeakEntity, Window};
use mailbox_service::platform::AppEvent;
use tokio::task::{AbortHandle, JoinHandle};
use uuid::Uuid;

use self::widgets::{Dialog, UndoNotice, row};

/// 主壳同步给扩展工作区的只读快照。
#[derive(Clone)]
pub struct WorkspacesShellSnapshot {
    /// 当前语言。
    pub i18n: I18n,
    /// 当前解析主题。
    pub theme: MailboxTheme,
    /// 当前账户列表。
    pub accounts: Vec<AccountSummary>,
    /// 当前主列表选中邮件（用于规则测试预览等）。
    pub selected_message_id: Option<String>,
    /// 应用是否处于锁定态。
    pub locked: bool,
}

/// 独立可维护的扩展工作区 GPUI 实体。
pub struct WorkspacesView {
    shell: WeakEntity<Shell>,
    service: ServiceContext,
    route: WorkspaceRoute,
    snapshot: WorkspacesShellSnapshot,
    focus: FocusHandle,
    search: Option<Entity<InputState>>,
    active: Option<(Uuid, AbortHandle)>,
    refresh_on_idle: bool,
    dialog: Option<Dialog>,
    dialog_focus: super::ui::confirmation::FocusCycle,
    dialog_scroll_focus: FocusHandle,
    dialog_scroll: gpui_kit::ScrollHandle,
    scroll_focus: FocusHandle,
    scroll: gpui_kit::ScrollHandle,
    notice: Option<(String, bool)>,
    notice_details_open: bool,
    list_error: Option<String>,
    list_details_open: bool,
    undo_notice: Option<UndoNotice>,
    temp: tempmail::PersonalInbox,
    global: tempmail_global::GlobalInbox,
    rule: rules::RuleCenter,
    ai: ai_center::AiCenter,
    contacts: contacts::Contacts,
    contact_focus: [FocusHandle; 4],
    tasks: tasks::Tasks,
}

impl WorkspacesView {
    /// 创建扩展工作区实体。
    #[must_use]
    pub fn new(
        shell: WeakEntity<Shell>,
        service: ServiceContext,
        snapshot: WorkspacesShellSnapshot,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        keys::bind(cx);
        Self {
            shell,
            service,
            snapshot,
            route: WorkspaceRoute::TempMail,
            focus: cx.focus_handle(),
            search: None,
            active: None,
            refresh_on_idle: false,
            dialog: None,
            dialog_focus: super::ui::confirmation::FocusCycle::new(
                cx.focus_handle(),
                cx.focus_handle(),
            ),
            dialog_scroll_focus: cx.focus_handle(),
            dialog_scroll: gpui_kit::ScrollHandle::new(),
            scroll_focus: cx.focus_handle(),
            scroll: gpui_kit::ScrollHandle::new(),
            notice: None,
            notice_details_open: false,
            list_error: None,
            list_details_open: false,
            undo_notice: None,
            temp: tempmail::PersonalInbox::default(),
            global: tempmail_global::GlobalInbox::default(),
            rule: rules::RuleCenter::default(),
            ai: ai_center::AiCenter::default(),
            contacts: contacts::Contacts::default(),
            contact_focus: std::array::from_fn(|_| cx.focus_handle().tab_index(0).tab_stop(true)),
            tasks: tasks::Tasks::default(),
        }
    }

    /// 切换当前激活的工作区。
    pub fn set_route(
        &mut self,
        route: WorkspaceRoute,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if route != WorkspaceRoute::TempMail {
            self.global.reset(cx);
        }
        if self.route != route {
            self.search = None;
            self.scroll = gpui_kit::ScrollHandle::new();
        }
        self.route = route;
        self.dialog = None;
        self.notice = None;
        self.list_error = None;
        self.undo_notice = None;
        self.dialog_focus.clear();
        self.focus.focus(window, cx);
        self.refresh_on_idle = self.active.is_some();
        self.refresh(false, window, cx);
        cx.notify();
    }

    /// 接收主壳状态同步。
    pub fn sync_shell(&mut self, snapshot: WorkspacesShellSnapshot, cx: &mut Context<Self>) {
        if self.snapshot.selected_message_id != snapshot.selected_message_id {
            self.rule.preview = None;
        }
        self.snapshot = snapshot;
        cx.notify();
    }

    /// 接收后端广播事件。
    pub fn on_app_event(&mut self, event: &AppEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.route != WorkspaceRoute::AiCenter || self.snapshot.locked {
            return;
        }
        if let AppEvent::AiJobChanged(id) = event
            && self
                .ai
                .job_id
                .as_deref()
                .and_then(|job| Uuid::parse_str(job).ok())
                == Some(*id)
        {
            self.ai.job_dirty = true;
            self.refresh_job_if_pending(window, cx);
        }
    }

    /// 锁屏时清理所有内存中的敏感数据与输入。
    pub fn clear_sensitive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, abort)) = self.active.take() {
            abort.abort();
        }
        self.temp.release_body(cx);
        self.global.release_body(cx);
        self.temp = tempmail::PersonalInbox::default();
        self.global = tempmail_global::GlobalInbox::default();
        self.rule = rules::RuleCenter::default();
        self.ai = ai_center::AiCenter::default();
        self.contacts = contacts::Contacts::default();
        self.tasks = tasks::Tasks::default();
        self.clear_search_value(window, cx);
        self.search = None;
        if let Some(dialog) = &self.dialog {
            dialog.clear(window, cx);
        }
        self.dialog = None;
        self.notice = None;
        self.list_error = None;
        self.undo_notice = None;
        self.dialog_focus.clear();
        self.refresh_on_idle = false;
        self.snapshot.locked = true;
        self.snapshot.accounts.clear();
        self.snapshot.selected_message_id = None;
        cx.notify();
    }

    /// 判断当前是否有输入框聚焦，用于阻止单键快捷键误触。
    #[must_use]
    pub fn typing(&self, window: &Window, cx: &App) -> bool {
        !self.snapshot.locked
            && (self.search_typing(window, cx)
                || self
                    .dialog
                    .as_ref()
                    .is_some_and(|dialog| dialog.typing(window, cx)))
    }

    fn text(&self, zh: &'static str, en: &'static str) -> &'static str {
        tr(self.snapshot.i18n, zh, en)
    }

    fn tell(&mut self, notice: impl Into<String>, error: bool, cx: &mut Context<Self>) {
        self.notice = Some((notice.into(), error));
        self.notice_details_open = false;
        self.undo_notice = None;
        cx.notify();
    }

    fn idle(&self) -> bool {
        !self.snapshot.locked && self.active.is_none()
    }

    fn writable(&self) -> bool {
        self.idle() && !self.service.observe_only()
    }

    fn account(&self, selected: Option<&str>) -> Option<&AccountSummary> {
        selected
            .and_then(|id| self.snapshot.accounts.iter().find(|a| a.account_id == id))
            .or_else(|| self.snapshot.accounts.first())
    }

    fn account_write(&self, id: &str) -> bool {
        self.writable()
            && self
                .snapshot
                .accounts
                .iter()
                .any(|a| a.account_id == id && !a.policy_read_only)
    }

    fn refresh(&mut self, manual: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.idle() {
            return;
        }
        self.notice = None;
        self.list_error = None;
        self.undo_notice = None;
        match self.route {
            WorkspaceRoute::TempMail => self.refresh_temp(manual, window, cx),
            WorkspaceRoute::Rules => self.load_rules(window, cx),
            WorkspaceRoute::AiCenter => self.load_ai(window, cx),
            WorkspaceRoute::Contacts => self.load_contacts(window, cx),
            WorkspaceRoute::Tasks => self.load_tasks(window, cx),
            _ => {}
        }
    }

    fn copy(&mut self, text: String, cx: &mut Context<Self>) {
        if !self.snapshot.locked {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.tell(self.text("已复制", "Copied"), false, cx);
        }
    }

    fn open_mail(&self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.snapshot.locked {
            let shell = self.shell.clone();
            window.defer(cx, move |window, cx| {
                let _ = shell.update(cx, |shell, cx| shell.open_mail_by_id(id, window, cx));
            });
        }
    }

    fn run<T: Send + 'static>(
        &mut self,
        task: impl Future<Output = Result<T, String>> + Send + 'static,
        apply: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.idle() {
            let job = self.service.run(task);
            self.watch(job, false, apply, window, cx);
        }
    }

    fn blocking<T: Send + 'static>(
        &mut self,
        task: impl FnOnce() -> Result<T, String> + Send + 'static,
        apply: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.idle() {
            let job = self.service.blocking(task);
            self.watch(job, false, apply, window, cx);
        }
    }

    fn read<T: Send + 'static>(
        &mut self,
        task: impl Future<Output = Result<T, String>> + Send + 'static,
        apply: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.idle() {
            self.watch(self.service.run(task), true, apply, window, cx);
        }
    }

    fn read_blocking<T: Send + 'static>(
        &mut self,
        task: impl FnOnce() -> Result<T, String> + Send + 'static,
        apply: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.idle() {
            self.watch(self.service.blocking(task), true, apply, window, cx);
        }
    }

    fn report_list_error(&mut self, error: impl Into<String>, cx: &mut Context<Self>) {
        self.list_error = Some(error.into());
        self.list_details_open = false;
        cx.notify();
    }

    fn watch<T: Send + 'static>(
        &mut self,
        job: JoinHandle<Result<T, String>>,
        list_read: bool,
        apply: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let token = Uuid::new_v4();
        let route = self.route;
        if list_read {
            self.list_error = None;
            self.list_details_open = false;
        }
        self.active = Some((token, job.abort_handle()));
        cx.spawn_in(window, async move |weak, cx| {
            let result = job
                .await
                .map_err(|error| error.to_string())
                .and_then(|inner| inner);
            let _ = weak.update_in(cx, |this, window, cx| {
                if this.snapshot.locked || this.active.as_ref().is_none_or(|(id, _)| *id != token) {
                    return;
                }
                this.active = None;
                match result {
                    Ok(value) => apply(this, value, window, cx),
                    Err(error) if list_read && this.route == route => {
                        this.report_list_error(error, cx);
                    }
                    Err(_) if list_read => {}
                    Err(error) => this.tell(error, true, cx),
                }
                if this.idle() && std::mem::take(&mut this.refresh_on_idle) {
                    this.refresh(false, window, cx);
                }
                this.refresh_job_if_pending(window, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
