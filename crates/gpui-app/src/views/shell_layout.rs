//! 三栏断点、折叠侧轨和全局工具条。
use super::{Layout, Pane, WorkspaceRoute, icons::IconName, shell::Shell};
use crate::theme::ThemeMode;
use gpui_kit::{
    AnyElement, AppContext, Context, Div, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px, rgb,
};

#[derive(Clone)]
struct Resize(Pane);

impl Render for Resize {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Shell {
    #[allow(clippy::too_many_lines, reason = "同一视图的层级与交互按阅读顺序声明")]
    pub(super) fn content(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if self.locked {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .child(self.toolbar(false, true, false, cx))
                .child(div().min_h_0().flex_1().child(self.lock_screen(cx)))
                .into_any_element();
        }
        let width = f32::from(window.viewport_size().width);
        let height = f32::from(window.viewport_size().height);
        let breakpoint = Layout::breakpoint(width);
        let mobile = breakpoint == 0;
        let mail = self.route == WorkspaceRoute::Mail;
        let mut panes = div()
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .id("pane-layout")
            .on_drag_move(cx.listener(
                |this, event: &gpui_kit::DragMoveEvent<Resize>, window, cx| {
                    this.drag_hover.set(None);
                    let Resize(pane) = *event.drag(cx);
                    let start = if pane == Pane::Sidebar {
                        0.
                    } else if this.layout.collapsed(Pane::Sidebar) {
                        24.
                    } else {
                        this.sidebar_width(f32::from(window.viewport_size().width))
                    };
                    this.layout.resize(
                        pane,
                        f32::from(event.event.position.x - event.bounds.origin.x) - start,
                    );
                    cx.notify();
                },
            ))
            .on_drop(cx.listener(|this, _: &Resize, window, cx| this.persist_native(window, cx)));
        if mobile {
            let pane = self.layout.narrow;
            panes = panes.child(if mail {
                match pane {
                    Pane::Sidebar => self.sidebar(width - 44., cx).into_any_element(),
                    Pane::List => self
                        .message_list(width - 44., window, cx)
                        .into_any_element(),
                    Pane::Reader => self.reader_or_compose(width - 44., height, cx),
                }
            } else {
                self.workspace(window, cx)
            });
        } else {
            let focus = mail && self.composer.is_focused();
            if mail && !focus {
                panes = panes.child(if self.layout.collapsed(Pane::Sidebar) {
                    self.rail(Pane::Sidebar, cx).into_any_element()
                } else {
                    div()
                        .w(px(self.sidebar_width(width)))
                        .flex_shrink_0()
                        .flex()
                        .min_h_0()
                        .child(self.sidebar(self.sidebar_width(width), cx))
                        .child(self.resize_handle(Pane::Sidebar, cx))
                        .into_any_element()
                });
            }
            if !mail {
                panes = panes.child(self.workspace(window, cx));
            } else if focus {
                panes = panes.child(self.reader_or_compose(width - 44., height, cx));
            } else {
                if self.layout.collapsed(Pane::List) {
                    panes = panes.child(self.rail(Pane::List, cx));
                } else {
                    let reader_collapsed = self.layout.collapsed(Pane::Reader);
                    let list_width = if reader_collapsed {
                        self.list_width(width) + self.reader_width(width) - 24.
                    } else {
                        self.list_width(width)
                    };
                    let column = if reader_collapsed {
                        div().flex_1()
                    } else {
                        div().w(px(self.list_width(width))).flex_shrink_0()
                    };
                    panes = panes.child(
                        column
                            .flex()
                            .min_w_0()
                            .min_h_0()
                            .child(self.message_list(list_width - 5., window, cx))
                            .child(self.resize_handle(Pane::List, cx)),
                    );
                }
                panes = if self.layout.collapsed(Pane::Reader) {
                    panes.child(self.rail(Pane::Reader, cx))
                } else {
                    panes.child(self.reader_or_compose(self.reader_width(width), height, cx))
                };
            }
        }
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(self.toolbar(mobile, false, width < 560., cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(self.activity_rail(cx))
                    .child(panes),
            )
            .when(self.compose_is_minimized(), |el| {
                el.child(self.compose_capsule(cx))
            })
            .when_some(
                cx.has_active_drag()
                    .then(|| self.active_drag_reason(window))
                    .flatten(),
                |el, reason| {
                    el.child(
                        div()
                            .absolute()
                            .bottom(px(8.))
                            .left(px(52.))
                            .max_w(px(365.))
                            .child(
                                div()
                                    .px(px(8.))
                                    .py(px(4.))
                                    .rounded(px(6.))
                                    .bg(rgb(self.theme.surface_raised))
                                    .text_color(rgb(self.theme.danger))
                                    .child(reason),
                            ),
                    )
                },
            )
            .when_some(
                self.feedback.as_ref().filter(|_| !cx.has_active_drag()),
                |el, feedback| el.child(self.feedback_bar(feedback, cx)),
            )
            .when(self.has_move_feedback() && !cx.has_active_drag(), |el| {
                el.child(self.move_feedback_view(cx))
            })
            .when_some(self.overlay.as_ref(), |el, overlay| {
                el.child(self.overlay_view(overlay, cx))
            })
            .into_any_element()
    }

    fn workspace(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if self.route == WorkspaceRoute::Tools {
            self.tools_directory(window, cx).into_any_element()
        } else if self.route.is_settings()
            || matches!(
                self.route,
                WorkspaceRoute::MailActivity | WorkspaceRoute::Unsubscribe
            )
        {
            self.settings_view.clone().into_any_element()
        } else {
            self.workspaces_view.clone().into_any_element()
        }
    }

    fn resize_handle(&self, pane: Pane, _cx: &Context<Self>) -> impl IntoElement {
        div()
            .id(format!("resize-{pane:?}"))
            .w(px(5.))
            .flex_shrink_0()
            .h_full()
            .cursor_col_resize()
            .bg(rgb(self.theme.border_soft))
            .on_drag(Resize(pane), |value, _, _, cx| cx.new(|_| value.clone()))
    }

    fn sidebar_width(&self, width: f32) -> f32 {
        self.layout
            .width(Pane::Sidebar)
            .min((226. + (width - 1040.) * 0.24).clamp(190., 360.))
    }

    fn list_width(&self, width: f32) -> f32 {
        let sidebar = if self.layout.collapsed(Pane::Sidebar) {
            24.
        } else {
            self.sidebar_width(width)
        };
        let reader_reserve = (416. + (width - 1024.) * 0.38).max(416.);
        self.layout
            .width(Pane::List)
            .min((width - 44. - sidebar - reader_reserve).max(280.))
    }

    fn reader_width(&self, width: f32) -> f32 {
        let sidebar = if self.layout.collapsed(Pane::Sidebar) {
            24.
        } else {
            self.sidebar_width(width)
        };
        let list = if self.layout.collapsed(Pane::List) {
            24.
        } else {
            self.list_width(width)
        };
        width - 44. - sidebar - list
    }

    fn rail(&self, pane: Pane, cx: &Context<Self>) -> impl IntoElement {
        self.pane_button(pane, cx)
            .w(px(24.))
            .h_full()
            .rounded_none()
            .border_l_1()
            .border_color(rgb(self.theme.border))
    }

    pub(super) fn pane_button(&self, pane: Pane, cx: &Context<Self>) -> gpui_kit::Stateful<Div> {
        let expanded = !self.layout.collapsed(pane);
        let (key, icon) = pane_action(pane, expanded);
        self.icon_button(
            format!("rail-{pane:?}"),
            self.i18n.text(key),
            icon,
            move |this, w, cx| this.toggle_pane(pane, w, cx),
            cx,
        )
        .aria_expanded(expanded)
        .aria_selected(expanded)
        .when(expanded, |el| el.bg(rgb(self.theme.selected)))
    }
}

pub(super) fn pane_action(pane: Pane, expanded: bool) -> (&'static str, IconName) {
    let (show, hide, icon) = match pane {
        Pane::Sidebar => (
            "native.ui.showFolders",
            "native.ui.hideFolders",
            IconName::PanelLeft,
        ),
        Pane::List => (
            "native.ui.showList",
            "native.ui.hideList",
            IconName::Columns2,
        ),
        Pane::Reader => (
            "native.ui.showReader",
            "native.ui.hideReader",
            IconName::PanelRight,
        ),
    };
    (if expanded { hide } else { show }, icon)
}

impl Shell {
    fn activity_rail(&self, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let route_button = |index: usize, route: WorkspaceRoute, icon: IconName| {
            let selected = self.route == route
                || (route == WorkspaceRoute::SettingsHome && self.route.is_settings())
                || (route == WorkspaceRoute::Tools
                    && super::shell_tools::tool(self.route).is_some());
            self.icon_button(
                ("workspace", index),
                route.label(self.i18n),
                icon,
                move |this, w, cx| {
                    this.navigate(route, w, cx);
                    if route == WorkspaceRoute::Mail {
                        this.layout.narrow = Pane::List;
                    }
                },
                cx,
            )
            .size(px(34.))
            .aria_selected(selected)
            .when(selected, |el| {
                el.bg(rgb(t.selected)).border_color(rgb(t.border))
            })
        };
        div()
            .w(px(44.))
            .flex_shrink_0()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(4.))
            .py(px(8.))
            .bg(rgb(t.background))
            .border_r_1()
            .border_color(rgb(t.border))
            .child(route_button(0, WorkspaceRoute::Mail, IconName::Mail))
            .child(route_button(1, WorkspaceRoute::Tools, IconName::LayoutGrid))
            .children(
                self.pinned_tool
                    .and_then(super::shell_tools::tool)
                    .map(|tool| route_button(2, tool.route, tool.icon)),
            )
            .child(route_button(
                3,
                WorkspaceRoute::SettingsHome,
                IconName::Settings,
            ))
            .child(div().flex_1())
            .child(
                self.icon_button(
                    "lock",
                    if self.lock_enabled {
                        self.i18n.text("native.actions.lock")
                    } else {
                        super::tr(self.i18n, "设置应用锁", "Set up app lock")
                    },
                    IconName::Lock,
                    |this, window, cx| {
                        if this.lock_enabled {
                            this.lock(window, cx);
                        } else {
                            this.open_setting("settings.privacy.app-lock", window, cx);
                        }
                    },
                    cx,
                )
                .size(px(34.)),
            )
            .child(
                self.icon_button(
                    "theme",
                    self.i18n.text("native.ui.theme"),
                    if t.dark {
                        IconName::Sun
                    } else {
                        IconName::Moon
                    },
                    |this, w, cx| {
                        this.mode = if this.theme.dark {
                            ThemeMode::Light
                        } else {
                            ThemeMode::Dark
                        };
                        this.persist_theme(w, cx);
                    },
                    cx,
                )
                .size(px(34.)),
            )
    }
}
