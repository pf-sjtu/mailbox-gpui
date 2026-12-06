//! 工具目录和设置深链的主壳入口。
use super::{Shell, WorkspaceRoute, icons::IconName, settings::search_settings, tr, ui};
use crate::{
    actions::{FirstTool, LastTool, NextTool, PrevTool, TOOL_DIRECTORY_CONTEXT},
    theme::{FONT_SIZES, SPACING},
};
use gpui_kit::{
    Context, Div, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, Window,
    div, prelude::FluentBuilder as _, px, rgb,
};

pub(super) const TOOLS: [Tool; 7] = [
    Tool {
        route: WorkspaceRoute::Contacts,
        key: "contacts",
        icon: IconName::Contact,
        zh: "查找联系人并管理分组",
        en: "Find contacts and manage groups",
    },
    Tool {
        route: WorkspaceRoute::Tasks,
        key: "tasks",
        icon: IconName::ListTodo,
        zh: "跟进需要处理的邮件和事项",
        en: "Follow up on mail and other tasks",
    },
    Tool {
        route: WorkspaceRoute::Rules,
        key: "rules",
        icon: IconName::ListFilter,
        zh: "自动整理符合条件的邮件",
        en: "Automatically organize matching messages",
    },
    Tool {
        route: WorkspaceRoute::AiCenter,
        key: "ai",
        icon: IconName::Sparkles,
        zh: "查看分诊结果并处理清理候选",
        en: "Review triage results and cleanup candidates",
    },
    Tool {
        route: WorkspaceRoute::Unsubscribe,
        key: "unsubscribe",
        icon: IconName::Mail,
        zh: "查找并处理可退订的订阅",
        en: "Find and review subscription links",
    },
    Tool {
        route: WorkspaceRoute::TempMail,
        key: "temporary-mail",
        icon: IconName::Mails,
        zh: "创建和查看临时邮件地址",
        en: "Create and view temporary addresses",
    },
    Tool {
        route: WorkspaceRoute::MailActivity,
        key: "mail-activity",
        icon: IconName::Calendar,
        zh: "查看收件趋势、发件人和域名",
        en: "Review mail trends, senders and domains",
    },
];

pub(super) struct Tool {
    pub route: WorkspaceRoute,
    pub key: &'static str,
    pub icon: IconName,
    zh: &'static str,
    en: &'static str,
}

fn tool_columns(window: &Window) -> usize {
    if window.viewport_size().width >= px(820.) {
        2
    } else {
        1
    }
}

pub(super) fn tool(route: WorkspaceRoute) -> Option<&'static Tool> {
    TOOLS.iter().find(|entry| entry.route == route)
}

impl Shell {
    /// 打开稳定设置 ID 并在控件渲染后聚焦。
    pub fn open_setting(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_scoped_setting(id, None, None, window, cx);
    }

    /// 在指定账户或发信身份内打开设置。
    pub fn open_scoped_setting(
        &mut self,
        id: &str,
        account_id: Option<String>,
        identity_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = search_settings(id).into_iter().find(|entry| entry.id == id) else {
            return;
        };
        let route = entry.tab.route();
        if self.composer.is_visible() && self.composer.protected(cx) {
            self.composer.next = Some(super::compose::Next::Setting(
                entry.id,
                account_id,
                identity_id,
            ));
            self.show_overlay(super::overlays::Overlay::SwitchDraft, window, cx);
            return;
        }
        if (route != self.route || account_id.is_some())
            && (self.route.is_settings() || self.route == WorkspaceRoute::Unsubscribe)
        {
            let account = account_id.clone();
            let identity = identity_id.clone();
            if self.settings_view.update(cx, |view, cx| {
                view.guard_leave(
                    Box::new(move |shell, window, cx| {
                        shell.open_scoped_setting(entry.id, account, identity, window, cx);
                    }),
                    window,
                    cx,
                )
            }) {
                return;
            }
        }
        self.navigate(route, window, cx);
        if self.route == route && !self.locked && self.overlay.is_none() {
            self.settings_view.update(cx, |view, cx| {
                view.focus_setting(entry, account_id, identity_id, window, cx);
            });
        }
    }

    pub(super) fn open_compose_identity_setting(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_scoped_setting(
            "settings.accounts.signature",
            self.composer.account.clone(),
            self.composer.identity.clone(),
            window,
            cx,
        );
    }

    pub(super) fn open_sync_preferences(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_setting("settings.mail.automatic-sync", window, cx);
    }

    /// 固定或取消固定这个工具。
    pub fn toggle_pinned_tool(
        &mut self,
        route: WorkspaceRoute,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if tool(route).is_none() || self.locked {
            return;
        }
        self.pinned_tool = (self.pinned_tool != Some(route)).then_some(route);
        self.persist_native(window, cx);
        cx.notify();
    }

    pub(super) fn tools_directory(&self, window: &Window, cx: &Context<Self>) -> Div {
        let columns = tool_columns(window);
        let heading = WorkspaceRoute::Tools.label(self.i18n);
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .p(px(SPACING[4]))
            .gap(px(SPACING[3]))
            .child(div().text_size(px(FONT_SIZES[6])).child(heading))
            .child(
                ui::scroll::viewport(
                    "tool-directory-scroll",
                    self.i18n.text("native.folder.detailsScroll"),
                    &self.tool_scroll_focus,
                    &self.tool_scroll,
                    div().flex().flex_col().gap(px(SPACING[2])).children(
                        TOOLS.chunks(columns).enumerate().map(|(row, entries)| {
                            div().flex().gap(px(SPACING[3])).children(
                                entries.iter().enumerate().map(|(column, entry)| {
                                    self.tool_row(row * columns + column, entry, cx)
                                        .flex_1()
                                        .min_w_0()
                                        .max_w(px(430.))
                                }),
                            )
                        }),
                    ),
                    self.theme,
                )
                .max_w(px(880.))
                .key_context(TOOL_DIRECTORY_CONTEXT)
                .on_action(cx.listener(|this, _: &NextTool, window, cx| {
                    let index = this.current_tool_index(window);
                    this.focus_tool((index + 1).min(TOOLS.len() - 1), window, cx);
                }))
                .on_action(cx.listener(|this, _: &PrevTool, window, cx| {
                    let index = this.current_tool_index(window);
                    this.focus_tool(index.saturating_sub(1), window, cx);
                }))
                .on_action(cx.listener(|this, _: &FirstTool, window, cx| {
                    this.focus_tool(0, window, cx);
                }))
                .on_action(cx.listener(|this, _: &LastTool, window, cx| {
                    this.focus_tool(TOOLS.len() - 1, window, cx);
                })),
            )
    }
    fn current_tool_index(&self, window: &Window) -> usize {
        self.tool_focus
            .iter()
            .position(|focus| focus.is_focused(window))
            .unwrap_or(0)
    }

    fn focus_tool(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.tool_focus[index].focus(window, cx);
        self.tool_scroll
            .scroll_to_item(index / tool_columns(window));
        window.refresh();
        window.prevent_default();
        cx.stop_propagation();
    }

    fn tool_row(&self, index: usize, entry: &Tool, cx: &Context<Self>) -> gpui_kit::Stateful<Div> {
        let theme = self.theme;
        let route = entry.route;
        let pinned = self.pinned_tool == Some(route);
        let label = route.label(self.i18n);
        let activate = cx.listener(move |this, (), window, cx| this.navigate(route, window, cx));
        let open = ui::on_activate(
            ui::nav_row(("tools-open", index), label, entry.icon, None, false, theme)
                .justify_start()
                .min_w_0()
                .track_focus(&self.tool_focus[index]),
            move |window, cx| activate(&(), window, cx),
        );
        let pin = if pinned {
            tr(self.i18n, "取消固定", "Unpin")
        } else {
            tr(self.i18n, "固定到图标栏", "Pin to activity bar")
        };
        let pin_control = self
            .icon_button(
                ("tool-pin", index),
                format!("{pin} · {label}"),
                IconName::Pin,
                move |this, window, cx| {
                    this.toggle_pinned_tool(route, window, cx);
                },
                cx,
            )
            .aria_selected(pinned)
            .when(pinned, |btn| btn.bg(rgb(theme.selected)));
        let row = div()
            .id(("tool-context", index))
            .when(cfg!(feature = "ui-harness") && index == 0, |row| {
                #[cfg(feature = "ui-harness")]
                return row
                    .relative()
                    .child(crate::harness::measure_polish_target("b4-tool-directory"));
                #[cfg(not(feature = "ui-harness"))]
                row
            })
            .flex()
            .flex_col()
            .items_start()
            .py(px(SPACING[1]))
            .border_b_1()
            .border_color(rgb(theme.border_soft))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(SPACING[1]))
                    .child(open)
                    .child(pin_control),
            )
            .child(
                div()
                    .text_size(px(FONT_SIZES[1]))
                    .text_color(rgb(theme.muted))
                    .pl(px(SPACING[3]))
                    .child(tr(self.i18n, entry.zh, entry.en)),
            );
        ui::context_menu::row_trigger(row, move |this, _, _| this.tool_context_menu(route), cx)
    }
}
