//! 设置工作区实体与页面路由。

mod accounts;
mod agents;
mod ai;
mod ai_status;
mod anchors;
mod appearance;
mod deid;
#[cfg(feature = "ui-harness")]
mod harness_b2;
mod jev;
mod leave;
mod logic;
mod navigation;
mod notifications;
mod page_groups;
mod search;
mod security;
mod security_keys;
mod signatures;
mod stats;
mod storage_units;
mod sync;
mod sync_runtime;
mod tempmail;
mod triage;
mod unsubscribe;
mod unsubscribe_links;
mod widgets;
mod wizard;
mod wizard_fields;
mod wizard_oauth;
mod wizard_resume;

pub use search::{SettingEntry, SettingsCategory, search_settings};

use super::{AccountSummary, SettingsTab, shell::Shell, tr};
use crate::{
    i18n::I18n,
    state::actions_bridge::ServiceContext,
    theme::{ListDensity, MailboxTheme, ThemeMode, ThemePalette},
};
use gpui_kit::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, Subscription, WeakEntity, Window,
    component::input::{InputEvent, InputState, TextareaState},
};
use mailbox_service::{
    platform::AppEvent,
    system::{settings_last_saved_get, settings_touch},
};
use std::collections::HashMap;
use widgets::{Job, TaskKind};

/// 主壳同步给设置视图的只读快照。
#[derive(Clone)]
pub struct SettingsShellSnapshot {
    /// 当前语言。
    pub i18n: I18n,
    /// 当前解析主题。
    pub theme: MailboxTheme,
    /// 当前配色。
    pub palette: ThemePalette,
    /// 当前明暗模式。
    pub mode: ThemeMode,
    /// 当前列表密度。
    pub density: ListDensity,
    /// 当前移动导航模式。
    pub mobile_navigation: String,
    /// 当前账户列表。
    pub accounts: Vec<AccountSummary>,
    /// 应用是否处于锁定态。
    pub locked: bool,
}

/// 独立可维护的设置工作区 GPUI 实体。
pub struct SettingsView {
    shell: WeakEntity<Shell>,
    service: ServiceContext,
    active: SettingsTab,
    snapshot: SettingsShellSnapshot,
    search: Entity<InputState>,
    target: Option<&'static str>,
    anchors: HashMap<&'static str, FocusHandle>,
    scoped_account: Option<String>,
    scoped_identity: Option<String>,
    expanded: std::collections::HashSet<&'static str>,
    leave: leave::LeaveState,
    fields: HashMap<&'static str, Entity<InputState>>,
    field_focus: HashMap<&'static str, [Subscription; 2]>,
    signature_body: Entity<TextareaState>,
    form: Forms,
    jobs: HashMap<&'static str, Job>,
    generation: u64,
    narrow_detail: bool,
    last_settings_tab: SettingsTab,
    category_focus: [gpui_kit::FocusHandle; 6],
    directory_focus: gpui_kit::FocusHandle,
    directory_scroll: gpui_kit::ScrollHandle,
    page_scroll: gpui_kit::ScrollHandle,
    page_scroll_focus: gpui_kit::FocusHandle,
    last_saved: Option<i64>,
    search_subscription: Subscription,
    fixed_focus: Vec<Subscription>,
}

#[derive(Default)]
struct Forms {
    accounts: accounts::Accounts,
    agents: agents::Agents,
    wizard: wizard::Wizard,
    sync: sync::Sync,
    notifications: notifications::Notifications,
    signatures: signatures::Signatures,
    security: security::Security,
    ai: ai::Ai,
    deid: deid::Deid,
    jev: jev::Jev,
    tempmail: tempmail::TempMail,
    stats: stats::Stats,
    unsubscribe: unsubscribe::Unsubscribe,
}

impl SettingsView {
    #[cfg(feature = "ui-harness")]
    pub(super) fn harness_reveal_field_row(&self, center: gpui_kit::Pixels, window: &mut Window) {
        let scroll = &self.page_scroll;
        let target = scroll.bounds().origin.y + scroll.bounds().size.height * 0.60;
        let y =
            (scroll.offset().y + target - center).clamp(-scroll.max_offset().y, gpui_kit::px(0.));
        scroll.set_offset(gpui_kit::point(gpui_kit::px(0.), y));
        window.refresh();
    }
    /// 创建设置工作区实体。
    #[must_use]
    pub fn new(
        shell: WeakEntity<Shell>,
        service: ServiceContext,
        snapshot: SettingsShellSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (search, search_subscription, signature_body, fixed_focus) =
            Self::fixed_inputs(window, cx);
        Self {
            shell,
            service,
            active: SettingsTab::Accounts,
            snapshot,
            search,
            target: None,
            anchors: search::SETTINGS
                .iter()
                .map(|entry| (entry.anchor, cx.focus_handle()))
                .collect(),
            scoped_account: None,
            scoped_identity: None,
            expanded: std::collections::HashSet::new(),
            leave: leave::LeaveState::new(cx),
            fields: HashMap::new(),
            field_focus: HashMap::new(),
            signature_body,
            form: Forms::default(),
            jobs: HashMap::new(),
            generation: 0,
            narrow_detail: true,
            last_settings_tab: SettingsTab::Accounts,
            category_focus: std::array::from_fn(|_| cx.focus_handle()),
            directory_focus: cx.focus_handle(),
            directory_scroll: gpui_kit::ScrollHandle::new(),
            page_scroll: gpui_kit::ScrollHandle::new(),
            page_scroll_focus: cx.focus_handle(),
            last_saved: None,
            search_subscription,
            fixed_focus,
        }
    }

    /// 切换当前激活的设置页。
    pub fn set_tab(&mut self, tab: SettingsTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.active != tab || !self.narrow_detail {
            self.page_scroll = gpui_kit::ScrollHandle::new();
        }
        self.active = tab;
        if !matches!(tab, SettingsTab::Stats | SettingsTab::Unsubscribe) {
            self.last_settings_tab = tab;
        }
        self.narrow_detail = true;
        self.target = None;
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    /// 接收主壳状态同步。
    pub fn sync_shell(&mut self, snapshot: SettingsShellSnapshot, cx: &mut Context<Self>) {
        let ids = |accounts: &[AccountSummary]| {
            accounts
                .iter()
                .map(|account| account.account_id.clone())
                .collect::<Vec<_>>()
        };
        if ids(&self.snapshot.accounts) != ids(&snapshot.accounts) {
            self.jobs.remove("notification-accounts-load");
        }
        self.snapshot = snapshot;
        cx.notify();
    }

    /// 接收后端广播事件。
    pub fn on_app_event(&mut self, event: &AppEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.snapshot.locked {
            return;
        }
        if matches!(event, AppEvent::AgentAuditChanged) && self.active == SettingsTab::Agents {
            cx.notify();
        }
        if let AppEvent::AiTriageStatus(status) = event {
            self.form.ai.status = Some(status.clone());
            cx.notify();
        }
    }

    /// 锁屏时清理所有内存中的敏感输入与状态。
    pub fn clear_sensitive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.snapshot.locked = true;
        self.snapshot.accounts.clear();
        self.generation = self.generation.wrapping_add(1);
        for field in self
            .fields
            .drain()
            .map(|(_, field)| field)
            .chain([self.search.clone()])
        {
            field.update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.signature_body
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.field_focus.clear();
        (
            self.search,
            self.search_subscription,
            self.signature_body,
            self.fixed_focus,
        ) = Self::fixed_inputs(window, cx);
        self.form = Forms::default();
        self.jobs.clear();
        self.last_saved = None;
        self.target = None;
        self.scoped_account = None;
        self.scoped_identity = None;
        self.leave = leave::LeaveState::new(cx);
        cx.notify();
    }

    /// 判断设置输入是否聚焦，避免误触单键快捷键。
    #[must_use]
    pub fn typing(&self, window: &Window, cx: &App) -> bool {
        !self.snapshot.locked
            && (self.search.focus_handle(cx).is_focused(window)
                || self
                    .fields
                    .values()
                    .any(|input| input.focus_handle(cx).is_focused(window))
                || self.signature_body.focus_handle(cx).is_focused(window))
    }

    fn fixed_inputs(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (
        Entity<InputState>,
        Subscription,
        Entity<TextareaState>,
        Vec<Subscription>,
    ) {
        let search = cx.new(|cx| InputState::new(window, cx));
        let subscription = cx.subscribe_in(
            &search,
            window,
            |view, source, event: &InputEvent, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => {
                    let query = source.read(cx).value();
                    if !query.trim().is_empty()
                        && let Some(entry) = search_settings(&query).first()
                    {
                        view.open_result(entry, window, cx);
                    }
                }
                _ => {}
            },
        );
        let signature = cx.new(|cx| TextareaState::new(window, cx));
        let focus = Self::track_focus(&search.focus_handle(cx), window, cx)
            .into_iter()
            .chain(Self::track_focus(&signature.focus_handle(cx), window, cx))
            .collect();
        (search, subscription, signature, focus)
    }

    fn track_focus(
        handle: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> [Subscription; 2] {
        let refresh_shell = |view: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            view.with_shell(window, cx, |_, _, cx| cx.notify());
        };
        [
            cx.on_focus(handle, window, refresh_shell),
            cx.on_blur(handle, window, refresh_shell),
        ]
    }

    fn local(&self, zh: &'static str, en: &'static str) -> &'static str {
        tr(self.snapshot.i18n, zh, en)
    }

    fn update_saved_time(&mut self, key: &'static str, window: &Window, cx: &Context<Self>) {
        // 写入数据库或 Windows 的设置不会修改 settings.json，使用后端统一戳记。
        if matches!(
            key,
            "signature-save"
                | "signature-identity-save"
                | "notification-account-save"
                | "dnd-save"
                | "key-trust-save"
                | "startup-save"
                | "account-change"
                | "onboarding-action"
                | "account-prepare"
                | "account-validate"
        ) {
            self.blocking(
                "saved-time",
                TaskKind::Read,
                || settings_touch().map(Some),
                window,
                cx,
                |this, value, _, _| this.last_saved = value,
            );
        } else {
            self.refresh_last_saved(window, cx);
        }
    }

    fn refresh_last_saved(&mut self, window: &Window, cx: &Context<Self>) {
        self.blocking(
            "saved-time",
            TaskKind::Read,
            settings_last_saved_get,
            window,
            cx,
            |this, value, _, _| this.last_saved = value,
        );
    }
}
