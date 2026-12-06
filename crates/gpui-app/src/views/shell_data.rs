//! 启动配置、事件合并、通知跳转和分页。
use super::{Pane, WorkspaceRoute, reader::MailSelection, shell::Shell};
use crate::{
    i18n::{I18n, Locale},
    state::{
        MailQuery, MailScope,
        actions_bridge::{PAGE_SIZE, apply_mail_page, mail_page, navigation},
        native_preferences::NativePreferences,
    },
    theme::{ListDensity, ThemeMode, ThemePalette},
};
use gpui_kit::{Context, Window};
use mailbox_core::{LayoutPreferenceDto, ThemePreferenceDto};
use mailbox_service::{
    dtos::{AppConfigDto, AppLockStatusDto},
    notifications::open::notification_take_open_target,
    platform::AppEvent,
    sync_commands::{AccountSyncRequestDto, account_sync_now},
    system::{app_lock_status, get_app_config, layout_preference_get, theme_preference_get},
};

#[derive(Clone, Copy)]
pub(super) enum Refresh {
    Replace,
    Merge,
    Append,
}

struct Bootstrap {
    native: Result<NativePreferences, String>,
    lock: Result<AppLockStatusDto, String>,
    theme: Option<ThemePreferenceDto>,
    layout: Option<LayoutPreferenceDto>,
    config: Option<AppConfigDto>,
}

impl Shell {
    pub(super) fn bootstrap(&mut self, window: &Window, cx: &Context<Self>) {
        let job = self.service.blocking(|| Bootstrap {
            native: NativePreferences::read(),
            lock: app_lock_status(),
            theme: theme_preference_get().ok().flatten(),
            layout: layout_preference_get().ok().flatten(),
            config: get_app_config().ok(),
        });
        let epoch = self.privacy_generation.current();
        self.join(job, window, cx, move |this, loaded, window, cx| {
            this.initialized = true;
            if let Ok(native) = loaded.native {
                this.account_order = native.account_order;
                this.outbox_ui.sort = native.outbox_sort;
                this.pinned_tool = super::shell_tools::TOOLS
                    .iter()
                    .find(|tool| native.pinned_tool.as_deref() == Some(tool.key))
                    .map(|tool| tool.route);
                this.folder_sort = if native.folder_sort == mailbox_service::SearchSort::Relevance {
                    mailbox_service::SearchSort::CreatedDesc
                } else {
                    native.folder_sort
                };
                this.search_sort = native.search_sort;
                this.density = if native.compact {
                    ListDensity::Compact
                } else {
                    ListDensity::Standard
                };
                if let Some(locale) = native.language.as_deref() {
                    this.i18n = I18n::new(if locale == "en-US" {
                        Locale::EnUs
                    } else {
                        Locale::ZhCn
                    });
                }
                if let Some(width) = native.sidebar {
                    this.layout.resize(Pane::Sidebar, width);
                }
                if let Some(width) = native.list {
                    this.layout.resize(Pane::List, width);
                }
                this.localize_inputs(window, cx);
            }
            this.state.config = loaded.config;
            if let Some(layout) = loaded.layout {
                this.layout.load(&layout);
            }
            if let Some(theme) = loaded.theme {
                this.palette = if theme.palette == "anthropic" {
                    ThemePalette::Anthropic
                } else {
                    ThemePalette::SandGraphite
                };
                this.mode = match theme.mode.as_str() {
                    "light" => ThemeMode::Light,
                    "dark" => ThemeMode::Dark,
                    _ => ThemeMode::System,
                };
            }
            this.apply_theme(window, cx);
            match loaded.lock {
                Ok(status) => {
                    this.lock_enabled = status.enabled;
                    if this.privacy_generation.accepts(epoch) {
                        this.locked = status.locked;
                        if status.locked {
                            this.enter_locked(window, cx);
                        } else {
                            this.sync_agent_confirmation(window, cx);
                            this.refresh_navigation(window, cx);
                            this.open_notification(window, cx);
                        }
                    }
                }
                Err(error) => {
                    this.lock_error = Some(error);
                }
            }
            cx.notify();
        });
    }

    fn remember_sync_completion(&mut self, report: mailbox_service::runtime::RunSnapshot) {
        self.state.sync.remove(&report.account_id);
        if report.status == "cancelled" {
            return;
        }
        if let Some(coverage) = report.coverage {
            self.state
                .sync_coverage
                .entry(report.account_id.clone())
                .or_default()
                .merge(coverage);
        }
        if let Some(error) = report.error {
            self.state.sync_errors.insert(report.account_id, error);
        } else {
            self.state.sync_errors.remove(&report.account_id);
        }
    }

    pub(crate) fn receive(
        &mut self,
        event: Option<AppEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, Some(AppEvent::SystemAppLocked)) {
            self.enter_locked(window, cx);
            return;
        }
        if let Some(AppEvent::WorkspaceRecycleRequested(generation)) = event {
            let protected = self.composer.protected(cx);
            let _ = mailbox_service::tray::workspace_lifecycle_set(protected, Some(generation));
            return;
        }
        if self.locked {
            self.notification_pending |= matches!(event, Some(AppEvent::NotificationOpenPending));
            return;
        }
        if matches!(
            event,
            Some(AppEvent::AgentConfirmRequested(_) | AppEvent::AgentConfirmChanged) | None
        ) {
            self.sync_agent_confirmation(window, cx);
        }
        let forwarded = event.clone();
        match event {
            Some(AppEvent::OutboxChanged) => self.outbox_queue_changed(window, cx),
            Some(AppEvent::SyncProgress(progress)) => {
                self.mark_empty_sync_started(&progress);
                self.state
                    .sync
                    .insert(progress.account_id.clone(), progress);
            }
            Some(AppEvent::SyncCompleted(report)) => {
                self.remember_sync_completion(report);
                self.refresh_navigation(window, cx);
            }
            Some(AppEvent::FolderHierarchyChanged { synced }) => {
                use super::tr;
                let text = match synced {
                    Some(true) => tr(self.i18n, "文件夹层级已同步", "Folder hierarchy synced"),
                    Some(false) => tr(
                        self.i18n,
                        "服务器拒绝了文件夹移动",
                        "Server rejected the folder move",
                    ),
                    None => tr(
                        self.i18n,
                        "文件夹移动结果待核验",
                        "Folder move needs verification",
                    ),
                };
                self.report(text.to_owned(), cx);
                self.refresh_navigation(window, cx);
            }
            Some(AppEvent::MessageMoveResolved {
                operation_id,
                confirmed,
                rejection,
            }) => {
                self.move_feedback
                    .resolve(operation_id, confirmed, rejection);
                if confirmed {
                    Self::redraw_move_undo_expiry(window, cx);
                }
                cx.notify();
                self.refresh_navigation(window, cx);
            }
            Some(AppEvent::AiMessageSummary(summary)) => {
                if let Some(reading) = self
                    .reading
                    .as_mut()
                    .filter(|r| r.mail.id == summary.message_id)
                {
                    reading.summary = Some(summary);
                }
                self.refresh_data(Refresh::Merge, window, cx);
            }
            Some(AppEvent::NotificationOpenPending) => self.open_notification(window, cx),
            Some(AppEvent::AiJobChanged(id)) => self.ai_job_changed(id, window, cx),
            Some(AppEvent::AiTriageStatus(_)) => self.refresh_data(Refresh::Merge, window, cx),
            Some(
                AppEvent::MailNew(_)
                | AppEvent::MailSnoozeDue { .. }
                | AppEvent::MailScheduledSend { .. },
            )
            | None => {
                self.refresh_navigation(window, cx);
            }
            _ => {}
        }
        if let Some(ref incoming) = forwarded {
            self.settings_view
                .update(cx, |view, cx| view.on_app_event(incoming, window, cx));
            self.workspaces_view
                .update(cx, |view, cx| view.on_app_event(incoming, window, cx));
        }
        cx.notify();
    }

    pub(super) fn refresh_navigation(&mut self, window: &Window, cx: &Context<Self>) {
        if self.locked {
            return;
        }
        if self.navigation_pending {
            self.refresh_pending = true;
            return;
        }
        self.navigation_pending = true;
        self.task(navigation(), window, cx, |this, result, window, cx| {
            this.navigation_pending = false;
            match result {
                Ok(data) => {
                    let live: std::collections::HashSet<_> = data
                        .accounts
                        .iter()
                        .map(|account| account.account_id.clone())
                        .collect();
                    this.state
                        .folders
                        .retain(|account, _| live.contains(account));
                    for (account, folders) in data.folders {
                        if let Some(previous) = this.state.folders.insert(account, folders) {
                            for folder in previous {
                                this.state.unread.remove(&folder.folder_id);
                            }
                        }
                    }
                    this.state.accounts = data.accounts;
                    if this.query.scope != MailScope::Outbox {
                        this.refresh_outbox_attention(window, cx);
                    }
                    this.state.unread.extend(data.unread);
                    if data.warning.is_none() || !data.saved.is_empty() {
                        this.state.saved = data.saved;
                    }
                    if let Some(error) = data.warning {
                        this.state.navigation_error = Some(error);
                    } else {
                        this.state.navigation_error = None;
                    }
                }
                Err(error) => this.state.navigation_error = Some(error),
            }
            this.refresh_data(Refresh::Merge, window, cx);
            this.sync_children(cx);
            if std::mem::take(&mut this.refresh_pending) {
                this.refresh_navigation(window, cx);
            }
            cx.notify();
        });
    }

    pub(super) fn refresh_data(&mut self, mode: Refresh, window: &Window, cx: &Context<Self>) {
        if self.locked {
            return;
        }
        if self.query.scope == MailScope::Outbox {
            if matches!(mode, Refresh::Replace) {
                self.cancel_list_read();
                self.list_cancelled = false;
                self.state.checked.clear();
            }
            self.refresh_outbox(window, cx);
            return;
        }
        let replace = matches!(mode, Refresh::Replace);
        let append = matches!(mode, Refresh::Append);
        if self.list_pending && !replace {
            self.list_refresh_queued |= !append;
            return;
        }
        let cursor = if append {
            let Some(cursor) = self.next_page.clone() else {
                return;
            };
            Some(cursor)
        } else {
            None
        };
        self.cancel_list_read();
        let generation = self.list_generation.advance();
        self.list_pending = true;
        self.list_cancelled = false;
        if replace {
            self.set_search_page_status(None, false, false);
            self.state.messages.clear();
            self.state.labels.clear();
            self.state.checked.clear();
            self.next_page = None;
            self.list_error = None;
            self.list_scroll = gpui_kit::UniformListScrollHandle::new();
            self.row_focus.get_mut().clear();
        }
        let limit = if replace || append {
            PAGE_SIZE
        } else {
            u32::try_from(self.state.messages.len())
                .unwrap_or(u32::MAX - 1)
                .max(PAGE_SIZE)
        };
        let accounts = self
            .state
            .accounts
            .iter()
            .map(|account| account.account_id.clone())
            .collect();
        let job = self.service.run(mail_page(
            self.query.clone(),
            accounts,
            cursor,
            self.current_list_sort(),
            limit,
        ));
        self.list_read = Some((std::time::Instant::now(), job.abort_handle()));
        if self.state.messages.is_empty() {
            Self::watch_list_wait(generation, window, cx);
        }
        self.join(job, window, cx, move |this, result, window, cx| {
            if !this.list_generation.accepts(generation) {
                return;
            }
            this.list_pending = false;
            this.list_read = None;
            match result {
                Ok(page) => {
                    let entries = page
                        .rows
                        .iter()
                        .filter_map(|mail| {
                            Some((mail.account_id.parse().ok()?, mail.message_id.parse().ok()?))
                        })
                        .collect();
                    this.record_search_page_status(&page);
                    if !apply_mail_page(&mut this.state.messages, page.rows, append) {
                        this.list_refresh_queued = false;
                        this.refresh_data(Refresh::Merge, window, cx);
                        return;
                    }
                    this.load_row_labels(entries, generation, window, cx);
                    this.next_page = page.next;
                    this.list_error = None;
                }
                Err(error) if append && error.contains("SEARCH_RESULTS_CHANGED") => {
                    this.refresh_data(Refresh::Merge, window, cx);
                }
                Err(error) => this.list_error = Some(error),
            }
            if std::mem::take(&mut this.list_refresh_queued) {
                this.refresh_data(Refresh::Merge, window, cx);
            }
            cx.notify();
        });
    }

    pub(super) fn cancel_list_read(&mut self) {
        if let Some((_, task)) = self.list_read.take() {
            self.list_generation.advance();
            task.abort();
        }
        self.list_pending = false;
        self.list_refresh_queued = false;
    }

    pub(super) fn set_query(
        &mut self,
        query: MailQuery,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.composer.is_open() && self.composer.protected(cx) {
            self.defer_query(query, window, cx);
            return;
        }
        self.apply_query(query, window, cx);
    }

    pub(super) fn apply_query(
        &mut self,
        query: MailQuery,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.query.scope == MailScope::Outbox || query.scope == MailScope::Outbox {
            self.outbox_ui.checked.clear();
            self.outbox_ui.selected = None;
        }
        self.query = query;
        self.route = WorkspaceRoute::Mail;
        self.layout.narrow = Pane::List;
        let text = self.query.search_text().unwrap_or_default().to_owned();
        self.search
            .update(cx, |input, cx| input.set_value(text, window, cx));
        self.refresh_data(Refresh::Replace, window, cx);
        cx.notify();
    }

    pub(super) fn submit_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut query = self.query.clone();
        if matches!(query.scope, MailScope::Saved(_)) {
            query.scope = MailScope::Inbox;
        }
        query.submit(&self.search.read(cx).value());
        self.set_query(query, window, cx);
    }

    pub(super) fn open_notification(&mut self, window: &Window, cx: &Context<Self>) {
        if self.locked {
            self.notification_pending = true;
            return;
        }
        if self.notification_in_flight {
            self.notification_pending = true;
            return;
        }
        self.notification_in_flight = true;
        self.notification_pending = false;
        self.task(
            notification_take_open_target(),
            window,
            cx,
            |this, result, window, cx| {
                this.notification_in_flight = false;
                if let Ok(Some(target)) = result {
                    let mut query = MailQuery {
                        scope: MailScope::Folder(target.folder_id.clone()),
                        ..MailQuery::default()
                    };
                    query.quick = crate::state::QuickFilter::All;
                    this.open_notification_mail(
                        query,
                        MailSelection {
                            id: target.message_id,
                            account_id: target.account_id,
                            folder_id: target.folder_id,
                            subject: target.subject,
                            sender: target.from_address.clone(),
                            from_address: target.from_address,
                            date: target.date_epoch,
                            seen: target.seen,
                            ..MailSelection::default()
                        },
                        window,
                        cx,
                    );
                }
                if this.notification_pending {
                    this.open_notification(window, cx);
                }
            },
        );
    }

    pub(super) fn sync_account(
        &mut self,
        account: Option<&str>,
        window: &Window,
        cx: &Context<Self>,
    ) {
        if !self.writable() {
            return;
        }
        let accounts: Vec<_> = self
            .state
            .accounts
            .iter()
            .filter(|entry| account.is_none_or(|account| account == entry.account_id))
            .map(|entry| entry.account_id.clone())
            .collect();
        for id in accounts {
            self.task(
                account_sync_now(AccountSyncRequestDto {
                    account_id: id.clone(),
                    lookback_days: Some(30),
                    history_backfill: false,
                    folder_id: None,
                    folder_ids: None,
                }),
                window,
                cx,
                move |this, result, window, cx| {
                    if let Err(error) = result {
                        this.state.sync_errors.insert(id, error);
                    }
                    this.refresh_navigation(window, cx);
                    cx.notify();
                },
            );
        }
    }
}
