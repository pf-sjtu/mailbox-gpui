//! 主窗口、栏宽和组件生命周期。

use super::operations::Feedback;
use super::{
    Layout, SettingsTab, WorkspaceRoute, compose::Composer, overlays::Overlay, reader::Reading,
};
use crate::{
    actions::{self, Command, KeyContext},
    i18n::I18n,
    state::actions_bridge::{PageCursor, ServiceContext},
    state::{Generation, MailQuery, MailState},
    theme::{FONT_SIZES, ListDensity, MailboxTheme, SPACING, ThemeMode, ThemePalette},
};
use gpui_kit::{
    AppContext, Context, Div, ElementId, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, Styled, Subscription, UniformListScrollHandle, Window,
    component::input::{InputEvent, InputState},
    div, px, rgb,
};
use mailbox_service::platform::AppEvent;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    future::Future,
};

/// 原生邮件主视图。扩展工作区从此取得服务与当前界面状态。
#[allow(clippy::struct_excessive_bools, reason = "异步服务状态可独立重叠")]
pub struct Shell {
    pub(crate) service: ServiceContext,
    pub(crate) i18n: I18n,
    pub(crate) palette: ThemePalette,
    pub(crate) mode: ThemeMode,
    pub(crate) density: ListDensity,
    pub(crate) theme: MailboxTheme,
    pub(crate) layout: Layout,
    pub(crate) route: WorkspaceRoute,
    pub(crate) state: MailState,
    pub(crate) query: MailQuery,
    pub(crate) focus: FocusHandle,
    pub(crate) search: Entity<InputState>,
    pub(crate) find: Entity<InputState>,
    pub(crate) prompt: Entity<InputState>,
    pub(super) palette_state: super::command_palette::PaletteState,
    pub(super) empty_folder_check: Option<uuid::Uuid>,
    pub(super) label_catalog: Vec<(String, gpui_kit::FocusHandle)>,
    pub(crate) passphrase: Entity<InputState>,
    pub(super) composer: Composer,
    pub(super) settings_view: Entity<super::settings::SettingsView>,
    pub(super) workspaces_view: Entity<super::workspaces::WorkspacesView>,
    pub(super) reading: Option<Reading>,
    pub(super) overlay: Option<Overlay>,
    pub(super) overlay_focus: super::ui::confirmation::FocusCycle,
    pub(super) overlay_scroll_focus: gpui_kit::FocusHandle,
    pub(super) context_menu: Option<super::ui::context_menu::OpenMenu>,
    pub(super) pending_row_reply: Option<(String, Command)>,
    pub(super) reader_body_focus: FocusHandle,
    pub(super) reader_header_focus: FocusHandle,
    pub(super) quick_filter_focus: [FocusHandle; 4],
    #[cfg(feature = "ui-harness")]
    pub(super) reader_clipboard: Option<String>,
    pub(super) agent_confirmation: super::agent_confirmation::AgentConfirmationView,
    pub(super) feedback: Option<Feedback>,
    pub(super) move_feedback: super::move_feedback::MoveFeedback,
    pub(crate) expanded: HashSet<String>,
    pub(super) account_order: Vec<String>,
    pub(super) pinned_tool: Option<WorkspaceRoute>,
    pub(super) tool_focus: [FocusHandle; 7],
    pub(super) sync_details_scroll:
        std::collections::HashMap<String, (FocusHandle, gpui_kit::ScrollHandle)>,
    pub(super) tool_scroll_focus: FocusHandle,
    pub(super) tool_scroll: gpui_kit::ScrollHandle,
    pub(super) opened_attachments:
        Vec<mailbox_service::sync_commands::attachment::PreparedAttachment>,
    pub(super) drag_hover: std::cell::Cell<Option<super::drag_mail::DragHover>>,
    pub(super) collapsed_folders: HashSet<String>,
    pub(crate) initialized: bool,
    pub(crate) locked: bool,
    pub(crate) lock_enabled: bool,
    pub(crate) working: bool,
    pub(crate) navigation_pending: bool,
    pub(crate) refresh_pending: bool,
    pub(crate) list_refresh_queued: bool,
    pub(super) outbox: Vec<super::operations::OutboxRow>,
    pub(super) outbox_ui: super::outbox_rules::OutboxUi,
    pub(crate) notification_in_flight: bool,
    pub(crate) list_pending: bool,
    pub(super) list_read: Option<(std::time::Instant, tokio::task::AbortHandle)>,
    pub(super) list_cancelled: bool,
    pub(crate) list_error: Option<String>,
    pub(crate) lock_error: Option<String>,
    pub(crate) list_generation: Generation,
    pub(crate) reader_generation: Generation,
    pub(crate) privacy_generation: Generation,
    pub(crate) next_page: Option<PageCursor>,
    pub(super) folder_sort: mailbox_service::SearchSort,
    pub(super) search_sort: mailbox_service::SearchSort,
    pub(super) search_total: Option<u64>,
    pub(super) search_positions_incomplete: bool,
    pub(super) search_legacy_fallback: bool,
    pub(super) sort_button: FocusHandle,
    pub(super) search_help_button: gpui_kit::FocusHandle,
    pub(super) search_help_panel: gpui_kit::FocusHandle,
    pub(super) detail_scroll: gpui_kit::ScrollHandle,
    pub(super) advanced_search: Option<super::mail_search::AdvancedForm>,
    pub(crate) list_scroll: UniformListScrollHandle,
    pub(super) row_focus: RefCell<HashMap<String, FocusHandle>>,
    pub(crate) notification_pending: bool,
    pub(super) remote_epoch: std::sync::Arc<std::sync::atomic::AtomicU64>,
    pub(super) preview_epoch: std::sync::Arc<std::sync::atomic::AtomicU64>,
    pub(super) trusted_senders: HashSet<(String, String)>,
    pub(crate) last_activity: Option<std::time::Instant>,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    /// 创建新窗口的工作区，同时读取真实运行配置。
    #[must_use]
    #[allow(clippy::too_many_lines, reason = "同一窗口状态按初始化顺序声明")]
    pub fn new(
        i18n: I18n,
        service: ServiceContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(i18n.text("native.shell.search")));
        let find =
            cx.new(|cx| InputState::new(window, cx).placeholder(i18n.text("native.reader.search")));
        let prompt = cx.new(|cx| InputState::new(window, cx));
        let passphrase = cx.new(|cx| InputState::new(window, cx).masked(true));
        let composer = Composer::new(window, cx);
        let mut subscriptions = vec![
            cx.observe_window_appearance(window, |this, window, cx| this.apply_theme(window, cx)),
            cx.observe(&find, |_, _, cx| cx.notify()),
            cx.subscribe(&find, |this, _, event, cx| {
                this.handle_find_enter(event, cx);
            }),
            cx.observe(&prompt, |_, _, cx| cx.notify()),
            cx.subscribe_in(&prompt, window, |this, _, event, window, cx| {
                this.palette_input(event, window, cx);
            }),
            cx.subscribe_in(
                &search,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.submit_search(window, cx);
                    } else if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                },
            ),
            cx.subscribe_in(
                &passphrase,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.unlock(window, cx);
                    }
                },
            ),
            cx.observe_keystrokes(move |this, _, window, cx| this.record_activity(window, cx)),
        ];
        subscriptions.extend(composer.subscribe(window, cx));
        let palette = ThemePalette::default();
        let mode = ThemeMode::default();
        let density = ListDensity::default();
        let theme = MailboxTheme::for_window(palette, mode, density, window.appearance());
        theme.apply_to_components(cx);
        super::shell_chrome::apply_native_titlebar(window, theme);
        let (settings_view, workspaces_view) =
            Self::init_children(i18n, theme, palette, mode, density, &service, window, cx);
        let mut this = Self {
            service,
            i18n,
            palette,
            mode,
            density,
            theme,
            layout: Layout::default(),
            route: WorkspaceRoute::Mail,
            state: MailState::default(),
            query: MailQuery::default(),
            focus,
            search,
            find,
            prompt,
            palette_state: super::command_palette::PaletteState::default(),
            empty_folder_check: None,
            label_catalog: Vec::new(),
            passphrase,
            composer,
            settings_view,
            workspaces_view,
            reading: None,
            overlay: None,
            overlay_focus: super::ui::confirmation::FocusCycle::new(
                cx.focus_handle(),
                cx.focus_handle(),
            ),
            overlay_scroll_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            context_menu: None,
            pending_row_reply: None,
            reader_body_focus: cx.focus_handle().tab_stop(true),
            reader_header_focus: cx.focus_handle(),
            quick_filter_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            #[cfg(feature = "ui-harness")]
            reader_clipboard: None,
            agent_confirmation: super::agent_confirmation::AgentConfirmationView::new(cx),
            feedback: None,
            move_feedback: super::move_feedback::MoveFeedback::default(),
            expanded: HashSet::new(),
            account_order: Vec::new(),
            pinned_tool: None,
            tool_focus: std::array::from_fn(|_| cx.focus_handle()),
            sync_details_scroll: std::collections::HashMap::new(),
            tool_scroll_focus: cx.focus_handle(),
            tool_scroll: gpui_kit::ScrollHandle::new(),
            opened_attachments: Vec::new(),
            drag_hover: std::cell::Cell::new(None),
            collapsed_folders: HashSet::new(),
            initialized: false,
            locked: true,
            lock_enabled: false,
            working: false,
            navigation_pending: false,
            refresh_pending: false,
            list_pending: false,
            list_read: None,
            list_cancelled: false,
            list_refresh_queued: false,
            outbox: Vec::new(),
            outbox_ui: super::outbox_rules::OutboxUi::default(),
            notification_in_flight: false,
            list_error: None,
            lock_error: None,
            list_generation: Generation::default(),
            reader_generation: Generation::default(),
            privacy_generation: Generation::default(),
            next_page: None,
            folder_sort: mailbox_service::SearchSort::CreatedDesc,
            search_sort: mailbox_service::SearchSort::CreatedDesc,
            search_total: None,
            search_positions_incomplete: false,
            search_legacy_fallback: false,
            sort_button: cx.focus_handle().tab_stop(true),
            search_help_button: cx.focus_handle().tab_stop(true),
            search_help_panel: cx.focus_handle(),
            detail_scroll: gpui_kit::ScrollHandle::new(),
            advanced_search: None,
            list_scroll: UniformListScrollHandle::new(),
            row_focus: RefCell::default(),
            notification_pending: false,
            last_activity: None,
            remote_epoch: std::sync::Arc::default(),
            preview_epoch: std::sync::Arc::default(),
            trusted_senders: HashSet::new(),
            _subscriptions: subscriptions,
        };
        this.bootstrap(window, cx);
        this
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "主壳初始化需要完整同步主题与服务快照"
    )]
    fn init_children(
        i18n: I18n,
        theme: MailboxTheme,
        palette: ThemePalette,
        mode: ThemeMode,
        density: ListDensity,
        service: &ServiceContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (
        Entity<super::settings::SettingsView>,
        Entity<super::workspaces::WorkspacesView>,
    ) {
        let weak = cx.weak_entity();
        let settings_snapshot = super::settings::SettingsShellSnapshot {
            i18n,
            theme,
            palette,
            mode,
            density,
            mobile_navigation: "tabs".to_owned(),
            accounts: Vec::new(),
            locked: true,
        };
        let workspaces_snapshot = super::workspaces::WorkspacesShellSnapshot {
            i18n,
            theme,
            accounts: Vec::new(),
            selected_message_id: None,
            locked: true,
        };
        let settings_view = cx.new(|cx| {
            super::settings::SettingsView::new(
                weak.clone(),
                service.clone(),
                settings_snapshot,
                window,
                cx,
            )
        });
        let workspaces_view = cx.new(|cx| {
            super::workspaces::WorkspacesView::new(
                weak,
                service.clone(),
                workspaces_snapshot,
                window,
                cx,
            )
        });
        (settings_view, workspaces_view)
    }

    /// 关闭原生窗口前检查是否需要保留正在编辑的输入。
    #[must_use]
    pub fn has_editor(&self) -> bool {
        self.composer.is_open()
    }

    /// 清理即将销毁的原生窗口所拥有的正文和输入状态。
    pub fn release_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.enter_locked(window, cx);
    }

    /// 当前宿主及共享 Tokio 调度器。
    #[must_use]
    pub const fn services(&self) -> &ServiceContext {
        &self.service
    }

    /// 当前只读邮箱快照。
    #[must_use]
    pub const fn mail_state(&self) -> &MailState {
        &self.state
    }

    /// 当前主题和密度。
    #[must_use]
    pub const fn theme(&self) -> MailboxTheme {
        self.theme
    }

    /// 当前界面语言。
    #[must_use]
    pub const fn language(&self) -> I18n {
        self.i18n
    }

    /// 切换工作区，锁定和草稿写入期间受保护。
    pub fn navigate(&mut self, route: WorkspaceRoute, window: &mut Window, cx: &mut Context<Self>) {
        let route = match route {
            WorkspaceRoute::Settings(tab) => tab.route(),
            other => other,
        };
        if self.locked {
            return;
        }
        if route != self.route
            && (self.route.is_settings() || self.route == WorkspaceRoute::Unsubscribe)
            && self.settings_view.update(cx, |view, cx| {
                view.guard_leave(
                    Box::new(move |shell, window, cx| shell.navigate(route, window, cx)),
                    window,
                    cx,
                )
            })
        {
            return;
        }
        if self.composer.guard_route(route, cx) {
            self.show_overlay(Overlay::SwitchDraft, window, cx);
            return;
        }
        self.route = route;
        match route {
            WorkspaceRoute::Settings(tab) => {
                self.settings_view
                    .update(cx, |view, cx| view.set_tab(tab, window, cx));
            }
            WorkspaceRoute::SettingsHome => {
                self.settings_view
                    .update(cx, |view, cx| view.directory(window, cx));
            }
            WorkspaceRoute::MailActivity | WorkspaceRoute::Unsubscribe => {
                let tab = if route == WorkspaceRoute::MailActivity {
                    SettingsTab::Stats
                } else {
                    SettingsTab::Unsubscribe
                };
                self.settings_view
                    .update(cx, |view, cx| view.set_tab(tab, window, cx));
            }
            WorkspaceRoute::Tools => {
                self.tool_focus[0].focus(window, cx);
            }
            WorkspaceRoute::Mail => {}
            other => {
                self.workspaces_view
                    .update(cx, |view, cx| view.set_route(other, window, cx));
            }
        }
        self.sync_children(cx);
        cx.notify();
    }

    pub(crate) fn sync_children(&self, cx: &mut Context<Self>) {
        let accounts: Vec<super::AccountSummary> = self
            .state
            .accounts
            .iter()
            .map(super::AccountSummary::from)
            .collect();
        let settings_snapshot = super::settings::SettingsShellSnapshot {
            i18n: self.i18n,
            theme: self.theme,
            palette: self.palette,
            mode: self.mode,
            density: self.density,
            mobile_navigation: self.layout.mobile_navigation.clone(),
            accounts: accounts.clone(),
            locked: self.locked,
        };
        let workspaces_snapshot = super::workspaces::WorkspacesShellSnapshot {
            i18n: self.i18n,
            theme: self.theme,
            accounts,
            selected_message_id: self.reading.as_ref().map(|r| r.mail.id.clone()),
            locked: self.locked,
        };
        self.settings_view
            .update(cx, |view, cx| view.sync_shell(settings_snapshot, cx));
        self.workspaces_view
            .update(cx, |view, cx| view.sync_shell(workspaces_snapshot, cx));
    }

    /// 供设置页提交外观/语言/密度/窄屏导航变更后统一生效并落盘。
    #[allow(clippy::too_many_arguments, reason = "外观页一次应用多项可选偏好")]
    pub(crate) fn apply_appearance_from_settings(
        &mut self,
        palette: Option<ThemePalette>,
        mode: Option<ThemeMode>,
        density: Option<ListDensity>,
        locale: Option<crate::i18n::Locale>,
        mobile_navigation: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut theme_key = None;
        if let Some(palette) = palette {
            self.palette = palette;
            theme_key = Some("appearance-palette");
        }
        if let Some(mode) = mode {
            self.mode = mode;
            theme_key = Some("appearance-mode");
        }
        if theme_key.is_some() {
            self.persist_theme_for(theme_key, window, cx);
        }
        if let Some(density) = density {
            self.set_density(density, window, cx);
            self.persist_native_for(Some("appearance-density"), window, cx);
        }
        if let Some(locale) = locale {
            self.set_language_for(locale, Some("appearance-language"), window, cx);
        }
        if let Some(mobile) = mobile_navigation {
            self.layout.mobile_navigation = mobile;
            let pref = self.layout.preference();
            self.join(
                self.service
                    .blocking(move || mailbox_service::system::layout_preference_set(pref)),
                window,
                cx,
                |this, result, _, cx| {
                    this.receipt_preference(Some("appearance-mobile"), result, cx);
                },
            );
        }
        self.sync_children(cx);
        cx.notify();
    }

    /// 供设置页/工作区在账户、配置或安全变更后刷新主壳数据。
    #[allow(dead_code, reason = "Wave 3 设置页与工作区共用扩展钩子")]
    pub(crate) fn reload_after_settings_change(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.bootstrap(window, cx);
        self.refresh_navigation(window, cx);
    }

    /// 供设置安全页立即触发锁定。
    #[allow(dead_code, reason = "Wave 3 设置页与工作区共用扩展钩子")]
    pub(crate) fn trigger_lock_from_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.lock_enabled = true;
        self.lock(window, cx);
    }

    /// 供 AI 摘要引用或待办项直接跳转打开指定邮件。
    #[allow(
        dead_code,
        clippy::needless_pass_by_value,
        reason = "Wave 3 工作区回调按值移交目标邮件 ID"
    )]
    pub(crate) fn open_mail_by_id(
        &mut self,
        message_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.locked {
            return;
        }
        if let Some(existing) = self
            .state
            .messages
            .iter()
            .find(|item| item.message_id == message_id)
            .map(super::reader::MailSelection::from)
        {
            self.route = WorkspaceRoute::Mail;
            self.layout.narrow = super::Pane::Reader;
            self.select_mail(existing, window, cx);
            return;
        }
        let Ok(uuid) = message_id.parse::<uuid::Uuid>() else {
            return;
        };
        mailbox_service::notifications::open::enqueue_open(uuid);
        self.route = WorkspaceRoute::Mail;
        self.open_notification(window, cx);
    }

    /// 供子视图汇报统一的非阻塞提示条。
    #[allow(dead_code, reason = "Wave 3 设置页与工作区共用扩展钩子")]
    pub(crate) fn show_feedback_text(
        &mut self,
        message: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.report(message.into(), cx);
    }

    /// 投递进程内服务事件。空事件表示广播丢失后重新对账。
    pub fn event(&mut self, event: Option<AppEvent>, window: &mut Window, cx: &mut Context<Self>) {
        self.receive(event, window, cx);
    }

    pub(crate) fn task<T: Send + 'static>(
        &self,
        task: impl Future<Output = T> + Send + 'static,
        window: &Window,
        cx: &Context<Self>,
        apply: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.join(self.service.run(task), window, cx, apply);
    }

    pub(crate) fn join<T: Send + 'static>(
        &self,
        job: tokio::task::JoinHandle<T>,
        window: &Window,
        cx: &Context<Self>,
        apply: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let epoch = self.privacy_generation.current();
        let cancel_on_drop = AbortOnDrop(job.abort_handle());
        cx.spawn_in(window, async move |weak, cx| {
            if let Ok(value) = job.await {
                let _ = weak.update_in(cx, move |this, window, cx| {
                    if this.privacy_generation.accepts(epoch) {
                        apply(this, value, window, cx);
                    }
                });
            }
            drop(cancel_on_drop);
        })
        .detach();
    }

    pub(crate) fn apply_theme(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.theme =
            MailboxTheme::for_window(self.palette, self.mode, self.density, window.appearance());
        self.theme.apply_to_components(cx);
        super::shell_chrome::apply_native_titlebar(window, self.theme);
        self.sync_children(cx);
        cx.notify();
    }

    pub(crate) fn writable(&self) -> bool {
        !self.service.observe_only() && !self.locked
    }

    pub(crate) fn button(
        &self,
        id: impl Into<ElementId>,
        title: impl Into<gpui_kit::SharedString>,
        primary: bool,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> gpui_kit::Stateful<Div> {
        let control = if primary {
            super::ui::primary(id, title, self.theme)
        } else {
            super::ui::secondary(id, title, self.theme)
        };
        Self::on_control(control, action, cx)
    }

    pub(super) fn on_control(
        control: gpui_kit::Stateful<Div>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> gpui_kit::Stateful<Div> {
        let activate = cx.listener(move |this, (), window, cx| {
            this.record_activity(window, cx);
            action(this, window, cx);
        });
        super::ui::on_activate(control, move |window, cx| activate(&(), window, cx))
    }

    pub(super) fn icon_button(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<gpui_kit::SharedString>,
        icon: super::icons::IconName,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> gpui_kit::Stateful<Div> {
        Self::on_control(
            super::ui::ghost_icon(id, label, icon, self.theme),
            action,
            cx,
        )
    }
}

struct AbortOnDrop(tokio::task::AbortHandle);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let typing = [&self.search, &self.find, &self.prompt, &self.passphrase]
            .into_iter()
            .any(|input| input.focus_handle(cx).is_focused(window))
            || self.composer.typing(window, cx)
            || ((self.route.is_settings()
                || matches!(
                    self.route,
                    WorkspaceRoute::MailActivity | WorkspaceRoute::Unsubscribe
                ))
                && self.settings_view.read(cx).typing(window, cx))
            || (!matches!(
                self.route,
                WorkspaceRoute::Mail | WorkspaceRoute::Settings(_)
            ) && self.workspaces_view.read(cx).typing(window, cx));
        let root = div()
            .id("mailbox")
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(rgb(self.theme.background))
            .text_color(rgb(self.theme.foreground))
            .font_family("Segoe UI")
            .text_size(px(FONT_SIZES[3]))
            .track_focus(&self.focus)
            .on_key_down(|event, window, cx| {
                if event.keystroke.key == "escape" && cx.stop_active_drag(window) {
                    cx.stop_propagation();
                }
            })
            .key_context(if self.overlay.is_some() {
                // 无输入的确认弹层保留主壳焦点，也应收到弹层 Escape。
                "MailboxShell MailboxOverlay"
            } else if typing
                || self.context_menu.is_some()
                || self.agent_confirmation.is_open()
                || self.locked
            {
                KeyContext::Shell.name()
            } else {
                "MailboxShell MailboxWorkspace"
            });
        macro_rules! bind {
            ($root:expr; $($action:ident),+ $(,)?) => {
                $root$(.on_action(cx.listener(|this, _: &actions::$action, window, cx| {
                    this.command(Command::$action, window, cx);
                })))+
            };
        }
        bind!(root; CommandPalette, NextMessage, PrevMessage, Reply, ReplyAll, Forward, Archive,
            MoveMessage, LabelMessage, SnoozeMessage, DeleteMessage, ToggleStar, ToggleRead,
            ComposeNew, FindInMessage, FocusSearch, ShowShortcuts, ToggleSelect, DismissOverlay, SyncNow, LockApp,
            ToggleSidebar, ToggleDensity)
        .child(self.content(window, cx))
        .children(self.context_menu_view(window, cx))
        .children(self.agent_confirmation_layer(cx))
    }
}

pub(crate) fn panel_head(theme: MailboxTheme) -> Div {
    div()
        .flex()
        .items_center()
        .min_w_0()
        .flex_shrink_0()
        .px(px(SPACING[3]))
        .py(px(SPACING[1]))
        .bg(rgb(theme.surface))
        .border_b_1()
        .border_color(rgb(theme.border_soft))
}
