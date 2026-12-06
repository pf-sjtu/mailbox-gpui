//! 扩展工作区共用的控件、字段和确认对话。

mod dialogs;

pub(super) use dialogs::{Dialog, FieldSpec};

use std::{rc::Rc, time::Duration};

use gpui_kit::{
    Context, Div, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div, px, rgb,
};

use super::{WorkspaceRoute, WorkspacesView};
use crate::theme::{FONT_SIZES, RADII, SPACING};
use crate::views::{SettingsTab, ui, ui::view_state};

pub(super) fn row() -> Div {
    div()
        .flex()
        .items_center()
        .flex_wrap()
        .gap(px(SPACING[2]))
        .min_w_0()
}

pub(super) fn column() -> Div {
    div().flex().flex_col().gap(px(SPACING[3])).min_w_0()
}

pub(super) fn optional(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

type Undo = Rc<dyn Fn(&mut WorkspacesView, &mut Window, &mut Context<WorkspacesView>)>;

pub(super) struct UndoNotice {
    id: uuid::Uuid,
    action: Undo,
}

impl WorkspacesView {
    pub(super) fn tell_undo(
        &mut self,
        message: impl Into<String>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tell(message, false, cx);
        let id = uuid::Uuid::new_v4();
        self.undo_notice = Some(UndoNotice {
            id,
            action: Rc::new(action),
        });
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |weak, cx| {
            executor.timer(Duration::from_secs(10)).await;
            let _ = weak.update_in(cx, |this, _, cx| {
                if this.undo_notice.as_ref().is_some_and(|undo| undo.id == id) {
                    this.undo_notice = None;
                    this.notice = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn notice_element(&self, cx: &Context<Self>) -> Option<Div> {
        let (text, error) = self.notice.as_ref()?;
        let theme = self.snapshot.theme;
        if *error {
            let diagnostic =
                || ui::feedback::inline(ui::feedback::Tone::Error, text.clone(), theme);
            if self.dialog.is_some() {
                return Some(diagnostic());
            }
            let i18n = self.snapshot.i18n;
            let detail_label = i18n.text(if self.notice_details_open {
                "native.b3.hideDiagnosticDetails"
            } else {
                "native.b3.showDiagnosticDetails"
            });
            return Some(
                div()
                    .px(px(SPACING[4]))
                    .child(
                        row()
                            .child(ui::feedback::inline(
                                ui::feedback::Tone::Error,
                                i18n.text("mail.operationFailed"),
                                theme,
                            ))
                            .child(
                                self.button(
                                    "workspace-diagnostic-details",
                                    detail_label,
                                    false,
                                    true,
                                    |this, _, cx| {
                                        this.notice_details_open = !this.notice_details_open;
                                        cx.notify();
                                    },
                                    cx,
                                )
                                .aria_expanded(self.notice_details_open),
                            ),
                    )
                    .children(self.notice_details_open.then(diagnostic)),
            );
        }
        let actions = self.undo_notice.as_ref().map(|undo| {
            let action = Rc::clone(&undo.action);
            self.button(
                "workspace-undo",
                self.snapshot.i18n.text("undo.action"),
                false,
                self.idle(),
                move |this, w, cx| action(this, w, cx),
                cx,
            )
            .into_any_element()
        });
        Some(ui::feedback::toast(text.clone(), actions, theme))
    }
}

impl WorkspacesView {
    pub(super) fn button(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        primary: bool,
        enabled: bool,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.snapshot.theme;
        let button = if primary && enabled {
            super::super::ui::primary(id, label, theme)
        } else {
            super::super::ui::secondary(id, label, theme)
        };
        self.on_control(button, enabled, action, cx)
    }

    pub(super) fn on_control(
        &self,
        button: Stateful<Div>,
        enabled: bool,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        if enabled && !self.snapshot.locked {
            let view = cx.weak_entity();
            ui::on_activate(button, move |window, cx| {
                let _ = view.update(cx, |this, cx| {
                    if !this.snapshot.locked {
                        action(this, window, cx);
                    }
                });
            })
        } else {
            button.tab_stop(false).opacity(0.45).cursor_default()
        }
    }

    pub(super) fn navigate_tool_setting(
        &self,
        tab: SettingsTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigate_from_tool(WorkspaceRoute::Settings(tab), window, cx);
    }

    pub(super) fn open_tool_setting(
        &self,
        id: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell = self.shell.clone();
        window.defer(cx, move |window, cx| {
            let _ = shell.update(cx, |shell, cx| shell.open_setting(id, window, cx));
        });
    }

    pub(super) fn navigate_from_tool(
        &self,
        route: WorkspaceRoute,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell = self.shell.clone();
        window.defer(cx, move |window, cx| {
            let _ = shell.update(cx, |shell, cx| shell.navigate(route, window, cx));
        });
    }

    pub(super) fn list_state(&self, has_rows: bool) -> view_state::ListState {
        view_state::ListState::from_load(has_rows, !self.idle(), self.list_error.is_some())
    }

    pub(super) fn list_failure(
        &self,
        title: &'static str,
        scope: &'static str,
        cx: &Context<Self>,
    ) -> Div {
        self.read_failure(
            title,
            scope,
            self.list_error.as_deref(),
            |this, w, cx| this.refresh(true, w, cx),
            cx,
        )
    }

    pub(super) fn cached_read_failure(
        &self,
        visible: bool,
        title: &'static str,
        cx: &Context<Self>,
    ) -> Option<Div> {
        self.list_error.as_deref().filter(|_| visible).map(|_| {
            self.list_failure(
                title,
                self.text(
                    "仍可查看上次读取的数据。",
                    "Previously loaded data is still available.",
                ),
                cx,
            )
        })
    }

    pub(super) fn read_failure(
        &self,
        title: &'static str,
        scope: &'static str,
        detail: Option<&str>,
        retry: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Div {
        let theme = self.snapshot.theme;
        let retry = self
            .button(
                "workspace-retry",
                self.snapshot.i18n.text("nav.smartFolderRetry"),
                false,
                self.idle(),
                retry,
                cx,
            )
            .into_any_element();
        let diagnostic = detail.map(|_| {
            self.button(
                "workspace-list-diagnostics",
                self.snapshot.i18n.text(if self.list_details_open {
                    "native.b3.hideDiagnosticDetails"
                } else {
                    "native.b3.showDiagnosticDetails"
                }),
                false,
                true,
                |this, _, cx| {
                    this.list_details_open = !this.list_details_open;
                    cx.notify();
                },
                cx,
            )
            .aria_expanded(self.list_details_open)
            .into_any_element()
        });
        view_state::failure(
            title,
            scope,
            std::iter::once(retry).chain(diagnostic),
            theme,
        )
        .children(
            detail.filter(|_| self.list_details_open).map(|text| {
                ui::feedback::inline(ui::feedback::Tone::Error, text.to_owned(), theme)
            }),
        )
    }

    pub(super) fn card(&self) -> Div {
        let theme = self.snapshot.theme;
        column()
            .p(px(SPACING[3]))
            .rounded(px(RADII[2]))
            .border_1()
            .border_color(rgb(theme.border_soft))
            .bg(rgb(theme.surface_raised))
    }

    pub(super) fn heading(&self, text: impl Into<SharedString>) -> Div {
        div()
            .text_size(px(FONT_SIZES[4]))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(self.snapshot.theme.foreground))
            .child(text.into())
    }

    pub(super) fn hint(&self, text: impl Into<SharedString>) -> Div {
        div()
            .text_size(px(FONT_SIZES[1]))
            .text_color(rgb(self.snapshot.theme.muted))
            .child(text.into())
    }

    pub(super) fn account_controls(&self, selected: Option<&str>, cx: &Context<Self>) -> Div {
        let mut accounts = row().child(self.hint(self.text("账户", "Account")));
        let active = if self.route == WorkspaceRoute::AiCenter {
            selected
        } else {
            self.account(selected).map(|a| a.account_id.as_str())
        };
        for (index, account) in self.snapshot.accounts.iter().enumerate() {
            let id = account.account_id.clone();
            let label = if account.display_name.is_empty() {
                &account.email
            } else {
                &account.display_name
            };
            accounts = accounts.child(self.on_control(
                super::super::ui::chip(
                    ("workspace-account", index),
                    label.clone(),
                    active == Some(id.as_str()),
                    self.snapshot.theme,
                ),
                self.idle(),
                move |this, window, cx| {
                    match this.route {
                        WorkspaceRoute::Rules => this.select_rule_account(id.clone()),
                        WorkspaceRoute::Contacts => {
                            if this.select_contact_account(id.clone()) {
                                this.clear_search_value(window, cx);
                            }
                        }
                        WorkspaceRoute::Tasks => this.select_task_account(id.clone()),
                        WorkspaceRoute::AiCenter => this.select_ai_account(id.clone()),
                        _ => return,
                    }
                    this.refresh(false, window, cx);
                },
                cx,
            ));
        }
        if self.snapshot.accounts.is_empty() {
            accounts =
                accounts.child(self.hint(self.text("没有可用账户", "No accounts available")));
        }
        accounts
    }
}
