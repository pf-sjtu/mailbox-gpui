//! 账号、文件夹及工作区导航。

use super::folder_tree::folder_sequence;
use super::{WorkspaceRoute, icons::IconName, overlays::Overlay, shell::Shell, tr, ui};
use crate::{
    actions::Command,
    state::{MailQuery, MailScope, QuickFilter, folder_presentation},
    theme::{FONT_SIZES, SPACING},
};

fn preset_columns(width: f32) -> usize {
    if width >= 212. { 2 } else { 4 }
}
use gpui_kit::{
    Context, Div, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, Window,
    div, prelude::FluentBuilder as _, px, rgb,
};

mod sync_status;

impl Shell {
    pub(super) fn title(&self) -> String {
        if let WorkspaceRoute::Settings(tab) = self.route {
            return tab.label(self.i18n).to_owned();
        }
        if self.route != WorkspaceRoute::Mail {
            return self.route.label(self.i18n).to_owned();
        }
        match &self.query.scope {
            MailScope::Inbox => tr(self.i18n, "统一收件箱", "Unified inbox").to_owned(),
            MailScope::Outbox => tr(self.i18n, "发件箱", "Outbox").to_owned(),
            MailScope::Folder(id) => self.folder_label(id),
            MailScope::Saved(_) => tr(self.i18n, "保存的搜索", "Saved search").to_owned(),
            MailScope::Snoozed => tr(self.i18n, "稍后处理", "Snoozed").to_owned(),
        }
    }

    pub(super) fn folder_label(&self, id: &str) -> String {
        self.state
            .folders
            .values()
            .find(|group| group.iter().any(|folder| folder.folder_id == id))
            .and_then(|group| folder_presentation::display(group, self.i18n).remove(id))
            .map_or_else(
                || folder_presentation::unavailable(self.i18n).to_owned(),
                |row| row.label(),
            )
    }

    pub(super) fn scope(
        &mut self,
        scope: MailScope,
        text: &str,
        quick: QuickFilter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut query = MailQuery {
            scope,
            quick,
            ..MailQuery::default()
        };
        query.submit(text);
        self.set_query(query, window, cx);
    }

    pub(super) fn write_button(&self, cx: &Context<Self>) -> gpui_kit::Stateful<Div> {
        let label = self.i18n.text("native.ui.compose");
        let button = if self.composer.is_visible() {
            ui::secondary_labeled_icon("write", label, IconName::PenLine, self.theme).h(px(34.))
        } else {
            ui::primary_icon("write", label, IconName::PenLine, self.theme)
        };
        Self::on_control(
            button,
            |this, w, cx| this.command(Command::ComposeNew, w, cx),
            cx,
        )
    }

    pub(super) fn sidebar(&self, width: f32, cx: &Context<Self>) -> Div {
        let unread = self.state.inbox_unread();
        let t = self.theme;
        let top = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .flex_shrink_0()
            .child(self.write_button(cx))
            .child(Self::on_control(
                ui::nav_row(
                    "inbox",
                    tr(self.i18n, "统一收件箱", "Unified inbox"),
                    IconName::Inbox,
                    (unread > 0).then(|| self.i18n.unread(unread)),
                    self.query.scope == MailScope::Inbox,
                    t,
                ),
                |this, w, cx| this.scope(MailScope::Inbox, "", QuickFilter::All, w, cx),
                cx,
            ))
            .child(Self::on_control(
                ui::nav_row(
                    "outbox",
                    tr(self.i18n, "发件箱", "Outbox"),
                    IconName::Send,
                    (self.outbox_ui.attention > 0).then(|| self.outbox_ui.attention.to_string()),
                    self.query.scope == MailScope::Outbox,
                    t,
                ),
                |this, w, cx| this.scope(MailScope::Outbox, "", QuickFilter::All, w, cx),
                cx,
            ))
            .child(self.presets(width, cx));
        let rows = div()
            .id("sidebar-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(rgb(t.border))
            .children(
                self.ordered_accounts()
                    .into_iter()
                    .map(|account| self.account_row(account, cx)),
            )
            .when_some(self.state.navigation_error.as_ref(), |row, error| {
                row.child(
                    div()
                        .text_color(rgb(self.theme.danger))
                        .child(error.clone())
                        .child(self.button(
                            "retry-nav",
                            tr(self.i18n, "重试", "Retry"),
                            false,
                            |this, w, cx| this.refresh_navigation(w, cx),
                            cx,
                        )),
                )
            });
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(rgb(self.theme.sidebar))
            .text_color(rgb(self.theme.sidebar_foreground))
            .p(px(SPACING[2]))
            .gap(px(SPACING[2]))
            .child(top)
            .child(rows)
    }

    #[allow(clippy::too_many_lines, reason = "筛选控件及其焦点按显示顺序声明")]
    fn presets(&self, width: f32, cx: &Context<Self>) -> Div {
        let presets = [
            ("unread", "未读", "Unread", "is:unread", IconName::Mail),
            ("starred", "星标", "Starred", "is:flagged", IconName::Star),
            (
                "attachment",
                "有附件",
                "Attachments",
                "has:attachment",
                IconName::Paperclip,
            ),
            ("snoozed", "稍后提醒", "Snoozed", "", IconName::Clock),
        ];
        let english_padding = if self.i18n.locale() == crate::i18n::Locale::EnUs {
            12.
        } else {
            0.
        };
        let columns = preset_columns(width - english_padding);
        let filters = div()
            .id("quick-filters")
            .key_context("MailboxQuickFilters")
            .role(gpui_kit::Role::RadioGroup)
            .aria_label(tr(self.i18n, "快速过滤", "Quick filters"))
            .mt(px(SPACING[2]))
            .flex()
            .flex_col()
            .gap(px(2.))
            .children(
                presets
                    .chunks(columns)
                    .enumerate()
                    .map(|(group_index, group)| {
                        div()
                            .flex()
                            .gap(px(4.))
                            .children(group.iter().copied().enumerate().map(
                                |(index, (key, zh, en, query, icon))| {
                                    let index = group_index * columns + index;
                                    let label = tr(self.i18n, zh, en);
                                    let selected = if key == "snoozed" {
                                        self.query.scope == MailScope::Snoozed
                                    } else {
                                        self.query.search == query
                                            && self.query.scope == MailScope::Saved(None)
                                    };
                                    let count = self.state.inbox_unread();
                                    let unread = (key == "unread" && count > 0).then(|| {
                                        if count > 99 {
                                            "99+".to_owned()
                                        } else {
                                            count.to_string()
                                        }
                                    });
                                    let button = if columns == 4 {
                                        ui::ghost_icon(key, label, icon, self.theme)
                                            .relative()
                                            .min_w_0()
                                            .w_0()
                                            .when(selected, |el| {
                                                el.bg(rgb(self.theme.sidebar_selected))
                                            })
                                            .when_some(unread, |el, count| {
                                                el.child(
                                                    div()
                                                        .absolute()
                                                        .right(px(2.))
                                                        .bottom_0()
                                                        .text_size(px(FONT_SIZES[0]))
                                                        .line_height(px(10.))
                                                        .px(px(2.))
                                                        .rounded(px(3.))
                                                        .bg(rgb(self.theme.surface_raised))
                                                        .child(count),
                                                )
                                            })
                                    } else {
                                        ui::tooltip(
                                            ui::quick_filter_row(
                                                key, label, icon, unread, selected, self.theme,
                                            ),
                                            label,
                                        )
                                        .px(px(4.))
                                        .gap(px(SPACING[1]))
                                    };
                                    Self::on_control(
                            button
                                        .track_focus(&self.quick_filter_focus[index])
                                        .on_key_down(cx.listener(
                                            move |this,
                                                  event: &gpui_kit::KeyDownEvent,
                                                  window,
                                                  cx| {
                                                let next = match event.keystroke.key.as_str() {
                                                    "left" => (index + 3) % 4,
                                                    "right" => (index + 1) % 4,
                                                    "up" => (index + 4 - columns) % 4,
                                                    "down" => (index + columns) % 4,
                                                    _ => return,
                                                };
                                                cx.stop_propagation();
                                                this.quick_filter_focus[next].focus(window, cx);
                                            },
                                        ))
                                        .h(px(26.))
                                        .flex_1()
                                        .role(gpui_kit::Role::RadioButton)
                                        .aria_toggled(if selected {
                                            gpui_kit::Toggled::True
                                        } else {
                                            gpui_kit::Toggled::False
                                        }),
                                    move |this, w, cx| {
                                        let scope = if key == "snoozed" {
                                            MailScope::Snoozed
                                        } else {
                                            MailScope::Saved(None)
                                        };
                                        this.scope(scope, query, QuickFilter::All, w, cx);
                                    },
                                    cx,
                                )
                                },
                            ))
                    }),
            );
        div()
            .flex()
            .flex_col()
            .child(filters)
            .children(self.state.saved.iter().map(|saved| {
                let account = saved.account_id.clone();
                let query = saved.query.clone();
                Self::on_control(
                    ui::nav_row(
                        format!("saved-{}", saved.id),
                        saved.name.clone(),
                        IconName::Bookmark,
                        None,
                        false,
                        self.theme,
                    ),
                    move |this, w, cx| {
                        this.scope(
                            MailScope::Saved(account.clone()),
                            &query,
                            QuickFilter::All,
                            w,
                            cx,
                        );
                    },
                    cx,
                )
                .justify_start()
            }))
    }

    #[allow(
        clippy::too_many_lines,
        reason = "账户树头、状态和子文件夹按显示顺序声明"
    )]
    fn account_row(&self, account: &mailbox_service::dtos::AccountDto, cx: &Context<Self>) -> Div {
        let id = &account.account_id;
        let key = id.clone();
        let first = self
            .state
            .accounts
            .first()
            .is_some_and(|account| account.account_id == *id);
        let expanded = first != self.expanded.contains(id);
        let name = if account.display_name.is_empty() {
            account.email.clone()
        } else {
            account.display_name.clone()
        };
        let status = self.account_status(account);
        let sync = id.clone();
        let new = id.clone();
        let menu_account = id.clone();
        let can_create =
            self.writable() && !account.policy_read_only && account.protocol == "ImapSmtp";
        let header = div()
            .flex()
            .items_center()
            .child(
                self.account_drag(
                    Self::on_control(
                        ui::tooltip(
                            ui::nav_row(
                                format!("account-{id}"),
                                name.clone(),
                                if expanded {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                },
                                None,
                                false,
                                self.theme,
                            ),
                            name,
                        )
                        .aria_expanded(expanded),
                        move |this, _, cx| {
                            if !this.expanded.remove(&key) {
                                this.expanded.insert(key.clone());
                            }
                            cx.notify();
                        },
                        cx,
                    )
                    .min_w_0()
                    .flex_1()
                    .justify_start()
                    .overflow_hidden(),
                    id,
                    cx,
                ),
            )
            .when(self.writable(), |row| {
                row.child(
                    self.icon_button(
                        format!("sync-account-{id}"),
                        crate::actions::catalog::ActionId::SyncAccount
                            .spec()
                            .label(self.i18n),
                        IconName::RefreshCw,
                        move |this, w, cx| this.sync_account(Some(&sync), w, cx),
                        cx,
                    ),
                )
            })
            .when(can_create, |row| {
                row.child(self.icon_button(
                    format!("new-folder-{id}"),
                    self.i18n.text("native.ui.newFolder"),
                    IconName::FolderPlus,
                    move |this, w, cx| {
                        this.show_overlay(Overlay::FolderCreate(new.clone(), None), w, cx);
                    },
                    cx,
                ))
            })
            .child(self.icon_button(
                format!("account-options-{id}"),
                tr(self.i18n, "账户操作", "Account actions"),
                IconName::Ellipsis,
                move |this, w, cx| {
                    let menu = this.account_context_menu(&menu_account);
                    this.open_context_menu(menu, w.mouse_position(), w, cx);
                },
                cx,
            ));
        #[cfg(feature = "ui-harness")]
        let header = header.when(
            self.state
                .accounts
                .first()
                .is_some_and(|account| account.account_id == *id),
            |header| {
                header
                    .relative()
                    .child(crate::harness::measure_polish_target("b4-account"))
            },
        );
        let mut block = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .mt(px(SPACING[1]))
            .child(header);
        if !status.is_empty() {
            block = block.child(
                div()
                    .px(px(SPACING[2]))
                    .text_size(px(FONT_SIZES[1]))
                    .text_color(rgb(self.theme.sidebar_muted))
                    .child(status),
            );
        }
        if let Some(details) = self.account_sync_detail(id, cx) {
            block = block.child(details);
        } else if let Some(error) = self.state.sync_errors.get(id) {
            block = block.child(
                div()
                    .px(px(SPACING[2]))
                    .text_size(px(FONT_SIZES[1]))
                    .text_color(rgb(self.theme.danger))
                    .child(error.clone()),
            );
        }
        if expanded && let Some(folders) = self.state.folders.get(id) {
            let names = folder_presentation::display(folders, self.i18n);
            let sequence = folder_sequence(folders, &self.collapsed_folders);
            block = block.children(sequence.into_iter().filter_map(|(folder, depth)| {
                let names = names.get(&folder.folder_id)?;
                Some(
                    self.folder_row(
                        folder,
                        names,
                        depth,
                        folders
                            .iter()
                            .any(|child| child.parent_id.as_deref() == Some(&folder.folder_id)),
                        cx,
                    ),
                )
            }));
        }
        block
    }

    fn account_status(&self, account: &mailbox_service::dtos::AccountDto) -> &'static str {
        use mailbox_service::runtime::SyncConnection;
        let coverage = self.state.sync_coverage.get(&account.account_id);
        if self.state.sync.contains_key(&account.account_id) {
            tr(self.i18n, "同步中", "Syncing")
        } else if account.status == "needs_auth"
            || coverage.is_some_and(|scope| scope.connection == SyncConnection::NeedsAuth)
        {
            tr(self.i18n, "需要认证", "Needs authentication")
        } else if coverage.is_some_and(|scope| scope.connection == SyncConnection::Offline) {
            tr(self.i18n, "离线", "Offline")
        } else if coverage
            .is_some_and(|scope| !scope.completed.is_empty() && !scope.retry.is_empty())
        {
            tr(
                self.i18n,
                "部分文件夹未完成",
                "Some folders still need to sync",
            )
        } else if self.state.sync_errors.contains_key(&account.account_id)
            || coverage.is_some_and(|scope| !scope.retry.is_empty())
        {
            tr(self.i18n, "同步未完成", "Sync incomplete")
        } else if account.policy_read_only {
            tr(self.i18n, "只读", "Read-only")
        } else {
            ""
        }
    }
}

#[cfg(test)]
mod preset_tests {
    use super::preset_columns;

    #[test]
    fn presets_fit_narrow_sidebar_without_forcing_a_single_row() {
        assert_eq!(preset_columns(212.), 2);
        assert_eq!(preset_columns(240.), 2);
        assert_eq!(preset_columns(428.), 2);
        assert_eq!(preset_columns(200.), 4);
    }
}
