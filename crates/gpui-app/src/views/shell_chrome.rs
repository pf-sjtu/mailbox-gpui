//! 原生标题栏下方的命令入口与客户端工具。
use super::{
    Pane, WorkspaceRoute,
    icons::{IconName, icon},
    shell::Shell,
    shell_layout::pane_action,
    ui::{
        self,
        context_menu::{Menu, MenuItem, dropdown},
    },
};
use crate::{actions::Command, theme::FONT_SIZES};
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement, ParentElement, StatefulInteractiveElement,
    Styled, div, prelude::FluentBuilder as _, px, rgb,
};

impl Shell {
    #[allow(
        clippy::too_many_lines,
        reason = "视图标题、命令入口和全局工具按布局顺序声明"
    )]
    pub(super) fn toolbar(
        &self,
        mobile: bool,
        locked: bool,
        narrow: bool,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let mail = self.route == WorkspaceRoute::Mail;
        let label = if locked {
            "Mailbox".to_owned()
        } else {
            self.title()
        };
        let nav = if self.layout.narrow == Pane::List {
            ("native.ui.openFolders", IconName::PanelLeft)
        } else {
            ("native.ui.backToList", IconName::ArrowLeft)
        };
        let caption = div()
            .flex_1()
            .h_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(icon(IconName::Mail, 16., t.muted))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label),
            );
        let commands = self.i18n.text("native.ui.searchCommands");
        let command_caption = if narrow {
            self.i18n.text("native.ui.commandsShort")
        } else {
            commands
        };
        let center = Self::on_control(
            ui::tooltip(ui::secondary("global-search", "", t), commands)
                .h(px(28.))
                .max_w(px(310.))
                .flex_1()
                .min_w_0()
                .justify_start()
                .aria_label(commands)
                .child(icon(IconName::Search, 14., t.muted))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(t.muted))
                        .child(command_caption),
                )
                .child(
                    div()
                        .ml_auto()
                        .flex_shrink_0()
                        .text_size(px(FONT_SIZES[0]))
                        .text_color(rgb(t.muted))
                        .child("Ctrl+K"),
                ),
            |this, w, cx| this.command(Command::CommandPalette, w, cx),
            cx,
        );
        div()
            .h(px(38.))
            .flex()
            .flex_shrink_0()
            .items_center()
            .min_w_0()
            .gap(px(8.))
            .pl(px(12.))
            .bg(rgb(t.background))
            .border_b_1()
            .border_color(rgb(t.border))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .when(mobile && mail && !locked, |row| {
                        row.child(self.icon_button(
                            "mobile-nav",
                            self.i18n.text(nav.0),
                            nav.1,
                            |this, _, cx| {
                                this.layout.narrow = match this.layout.narrow {
                                    Pane::List => Pane::Sidebar,
                                    Pane::Sidebar | Pane::Reader => Pane::List,
                                };
                                cx.notify();
                            },
                            cx,
                        ))
                    })
                    .when(mail && !locked, |row| row.child(caption)),
            )
            .when(!locked, |row| row.child(center))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(2.))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .when(mail && !locked, |row| {
                        row.child(self.chrome_mail_tools(mobile, cx))
                    }),
            )
    }

    fn chrome_mail_tools(&self, mobile: bool, cx: &Context<Self>) -> Div {
        let t = self.theme;
        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .flex_shrink_0()
            .when(mobile && self.layout.narrow == Pane::List, |row| {
                row.child(self.write_button(cx).h(px(28.)))
            })
            .child(self.icon_button(
                "density",
                self.i18n.text("native.actions.density"),
                IconName::Rows3,
                |this, w, cx| this.command(Command::ToggleDensity, w, cx),
                cx,
            ))
            .child({
                let action = crate::actions::catalog::ActionId::SyncAll.spec();
                let label = action.label(self.i18n);
                if let Some(reason) = self.sync_unavailable(None) {
                    ui::ghost_icon("sync", format!("{label} · {reason}"), action.icon, t)
                        .tab_stop(false)
                        .a11y_synthetic_children(|builder| builder.parent_node().set_disabled())
                        .opacity(0.6)
                } else {
                    self.icon_button(
                        "sync",
                        label,
                        action.icon,
                        |this, w, cx| this.command(Command::SyncNow, w, cx),
                        cx,
                    )
                    .when(!self.state.sync.is_empty(), |el| el.bg(rgb(t.selected)))
                }
            })
            .when(!mobile, |row| {
                let i18n = self.i18n;
                let label = i18n.text("native.ui.layoutMenu");
                let items = [Pane::Sidebar, Pane::List, Pane::Reader]
                    .into_iter()
                    .map(|pane| {
                        let (key, icon) = pane_action(pane, !self.layout.collapsed(pane));
                        MenuItem::new(i18n.text(key), move |this, w, cx| {
                            this.toggle_pane(pane, w, cx);
                        })
                        .icon(icon)
                    })
                    .collect();
                row.child(dropdown(
                    "pane-layout-anchor",
                    ui::ghost_icon("pane-layout-menu", label, IconName::Columns2, t),
                    Menu {
                        title: label.into(),
                        items,
                    },
                    cx.weak_entity(),
                ))
            })
    }
}

#[cfg(windows)]
pub(super) fn apply_native_titlebar(window: &gpui_kit::Window, theme: crate::theme::MailboxTheme) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    if let Ok(handle) = HasWindowHandle::window_handle(window)
        && let RawWindowHandle::Win32(handle) = handle.as_raw()
    {
        mailbox_windows_events::set_titlebar_theme(
            handle.hwnd.get(),
            theme.dark,
            theme.background,
            theme.foreground,
        );
    }
}

#[cfg(not(windows))]
pub(super) fn apply_native_titlebar(_: &gpui_kit::Window, _: crate::theme::MailboxTheme) {}
