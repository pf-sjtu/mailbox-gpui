//! 工具工作区的滚动视图及弹层。
use super::{WorkspacesView, row};
use crate::{
    theme::{FONT_SIZES, SPACING},
    views::{WorkspaceRoute, shell::panel_head},
};
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

impl WorkspacesView {
    pub(super) fn tool_list_detail(list: Div, detail: Option<Div>) -> Div {
        let Some(detail) = detail else {
            return list.max_w(px(740.));
        };
        div()
            .flex()
            .items_start()
            .gap(px(SPACING[4]))
            .child(list.flex_1().min_w_0())
            .child(div().flex_1().min_w_0().child(detail))
    }
}

impl Render for WorkspacesView {
    #[expect(
        clippy::too_many_lines,
        reason = "视图按阅读顺序声明控件、状态和对应动作"
    )]
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_search(window, cx);
        let theme = self.snapshot.theme;
        let shell = self.shell.clone();
        let wide = window.viewport_size().width >= px(1040.);
        let detail_tool = matches!(
            self.route,
            WorkspaceRoute::Contacts | WorkspaceRoute::Rules | WorkspaceRoute::TempMail
        );
        let content_width = if detail_tool && wide { 1060. } else { 740. };
        let body = if self.snapshot.locked {
            div().into_any_element()
        } else {
            match self.route {
                WorkspaceRoute::TempMail => self.render_temp(wide, cx).into_any_element(),
                WorkspaceRoute::Rules => self
                    .render_rules(window.viewport_size().width < px(640.), wide, cx)
                    .into_any_element(),
                WorkspaceRoute::AiCenter => self.render_ai(cx).into_any_element(),
                WorkspaceRoute::Contacts => self.render_contacts(wide, cx).into_any_element(),
                WorkspaceRoute::Tasks => self.render_tasks(cx).into_any_element(),
                _ => div().into_any_element(),
            }
        };
        let root = div().id("extended-workspace");
        self.with_cleanup_keys(root, cx)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::workspace_key))
            .flex()
            .flex_col()
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(rgb(theme.surface))
            .text_color(rgb(theme.foreground))
            .text_size(px(FONT_SIZES[2]))
            .child(
                panel_head(theme)
                    .justify_between()
                    .flex_wrap()
                    .child(
                        div()
                            .text_size(px(FONT_SIZES[5]))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.route.label(self.snapshot.i18n)),
                    )
                    .child(
                        row()
                            .child(self.button(
                                "workspace-mail",
                                self.text("返回邮件", "Back to mail"),
                                false,
                                self.dialog.is_none(),
                                move |this, w, cx| {
                                    this.global.reset(cx);
                                    let shell = shell.clone();
                                    w.defer(cx, move |window, cx| {
                                        let _ = shell.update(cx, |shell, cx| {
                                            shell.navigate(WorkspaceRoute::Mail, window, cx);
                                        });
                                    });
                                },
                                cx,
                            ))
                            .child(self.button(
                                "workspace-refresh",
                                self.text("刷新", "Refresh"),
                                false,
                                self.idle() && self.dialog.is_none(),
                                |this, w, cx| this.refresh(true, w, cx),
                                cx,
                            )),
                    ),
            )
            .children(
                self.active
                    .as_ref()
                    .map(|_| self.hint(self.text("正在处理…", "Working…"))),
            )
            .children(
                self.dialog
                    .is_none()
                    .then(|| self.notice_element(cx))
                    .flatten(),
            )
            .child(
                crate::views::ui::scroll::viewport(
                    format!("workspace-content-{:?}", self.route),
                    self.snapshot
                        .i18n
                        .text("native.b3.useArrowKeysOrTheWheelToScroll"),
                    &self.scroll_focus,
                    &self.scroll,
                    div()
                        .flex_1()
                        .px(px(SPACING[4]))
                        .py(px(SPACING[3]))
                        .child(div().w_full().max_w(px(content_width)).child(body)),
                    theme,
                )
                .flex_1(),
            )
            .children(self.dialog.as_ref().map(|dialog| {
                div()
                    .id("workspace-modal")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .bg(crate::theme::AlphaColor {
                        rgb: theme.surface,
                        opacity: 0.94,
                    }
                    .hsla())
                    .child(
                        div()
                            .id("workspace-modal-scroll")
                            .w_full()
                            .max_w(px(720.))
                            .max_h_full()
                            .overflow_y_scroll()
                            .px(px(SPACING[4]))
                            .py(px(SPACING[3]))
                            .children(
                                self.notice
                                    .as_ref()
                                    .filter(|_| {
                                        self.dialog
                                            .as_ref()
                                            .is_some_and(|dialog| !dialog.is_confirmation())
                                    })
                                    .and_then(|_| self.notice_element(cx)),
                            )
                            .child(self.render_dialog(dialog, cx)),
                    )
            }))
    }
}
