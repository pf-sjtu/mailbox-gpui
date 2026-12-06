use super::{
    SettingEntry, SettingsCategory, SettingsTab, SettingsView, search_settings, widgets::row,
};
use crate::{
    theme::{FONT_SIZES, SPACING},
    views::{
        WorkspaceRoute,
        icons::{IconName, icon},
        ui,
    },
};
use gpui_kit::{
    Context, Div, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render,
    StatefulInteractiveElement, Styled, Window, component::input::Input, div,
    prelude::FluentBuilder as _, px, rgb,
};

impl SettingsView {
    pub(in crate::views) fn directory(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active != self.last_settings_tab {
            self.page_scroll = gpui_kit::ScrollHandle::new();
            self.active = self.last_settings_tab;
        }
        self.narrow_detail = false;
        self.target = None;
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    fn header(&self, narrow: bool, cx: &Context<Self>) -> Div {
        let theme = self.snapshot.theme;
        let search_label = self.snapshot.i18n.text("native.ui.searchSettings");
        row()
            .justify_between()
            .min_w_0()
            .flex_shrink_0()
            .gap(px(SPACING[2]))
            .p(px(SPACING[4]))
            .child(
                div()
                    .text_size(px(FONT_SIZES[5]))
                    .child(WorkspaceRoute::SettingsHome.label(self.snapshot.i18n)),
            )
            .child(
                div().min_w(px(160.)).flex_1().max_w(px(360.)).child(
                    Input::new(&self.search).aria_label(search_label).prefix(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(icon(IconName::Search, 14., theme.muted))
                            .when(self.search.read(cx).value().is_empty(), |prefix| {
                                prefix.child(self.hint(search_label))
                            }),
                    ),
                ),
            )
            .when_some(
                self.last_saved
                    .filter(|_| !narrow)
                    .and_then(|time| chrono::DateTime::from_timestamp(time, 0)),
                |header, time| {
                    header.child(self.hint(format!(
                            "{} {}",
                            self.local("最近保存", "Last saved"),
                            time.with_timezone(&chrono::Local)
                                .format("%Y-%m-%d %H:%M %:z")
                        )))
                },
            )
            .border_b_1()
            .border_color(rgb(theme.border))
    }

    fn category_directory(&self, compact: bool, cx: &Context<Self>) -> Div {
        let i18n = self.snapshot.i18n;
        div().flex().flex_col().gap(px(SPACING[1])).children(
            SettingsCategory::ALL
                .into_iter()
                .enumerate()
                .map(|(index, category)| {
                    let title = category.label(i18n);
                    let item = ui::nav_row(
                        ("settings-category", index),
                        title,
                        category.icon(),
                        None,
                        (compact || self.narrow_detail)
                            && category == SettingsCategory::for_tab(self.active),
                        self.snapshot.theme,
                    )
                    .justify_start()
                    .w_full()
                    .track_focus(&self.category_focus[index])
                    .on_key_down(cx.listener(
                        move |this, event: &KeyDownEvent, window, cx| {
                            let last = SettingsCategory::ALL.len() - 1;
                            let next = match event.keystroke.key.as_str() {
                                "up" => index.saturating_sub(1),
                                "down" => (index + 1).min(last),
                                "home" => 0,
                                "end" => last,
                                _ => return,
                            };
                            this.category_focus[next].focus(window, cx);
                            this.directory_scroll.scroll_to_item(next);
                            window.refresh();
                            window.prevent_default();
                            cx.stop_propagation();
                        },
                    ));
                    let item = Self::on_control(
                        item,
                        move |this, window, cx| {
                            this.change_tab(category.default_tab(), window, cx);
                        },
                        cx,
                    );
                    div().min_w_0().child(item).when(!compact, |entry| {
                        entry.child(self.hint(category.description(i18n)).pl(px(SPACING[4])))
                    })
                }),
        )
    }

    fn matches(&self, query: &str, cx: &Context<Self>) -> Div {
        let i18n = self.snapshot.i18n;
        let results = search_settings(query);
        if results.is_empty() {
            return self.hint(self.local("没有匹配的设置", "No matching settings"));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(SPACING[1]))
            .children(results.into_iter().map(|entry| {
                let label = format!(
                    "{} · {} · {}",
                    entry.name(i18n),
                    entry.location(i18n),
                    entry.purpose(i18n)
                );
                self.button(
                    entry.id,
                    label,
                    false,
                    move |this, window, cx| {
                        this.open_result(entry, window, cx);
                    },
                    cx,
                )
                .w_full()
                .h_auto()
                .min_h(px(34.))
                .whitespace_normal()
                .justify_start()
            }))
    }

    pub(super) fn open_result(
        &self,
        entry: &'static SettingEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_shell(window, cx, move |shell, window, cx| {
            shell.open_setting(entry.id, window, cx);
        });
    }

    pub(super) fn change_tab(&self, tab: SettingsTab, window: &mut Window, cx: &mut Context<Self>) {
        self.with_shell(window, cx, move |shell, window, cx| {
            shell.navigate(WorkspaceRoute::Settings(tab), window, cx);
        });
    }

    fn sections(&self, category: SettingsCategory, cx: &Context<Self>) -> Div {
        let tabs: &[SettingsTab] = match category {
            SettingsCategory::Accounts => &[SettingsTab::Accounts, SettingsTab::Signatures],
            SettingsCategory::Mail => &[SettingsTab::Sync, SettingsTab::Notifications],
            SettingsCategory::Advanced => &[SettingsTab::Agents, SettingsTab::TempMail],
            _ => &[],
        };
        row().children(tabs.iter().copied().map(|tab| {
            Self::on_control(
                ui::segment(
                    ("settings-section", tab as usize),
                    tab.label(self.snapshot.i18n),
                    tab == self.active,
                    self.snapshot.theme,
                ),
                move |this, window, cx| this.change_tab(tab, window, cx),
                cx,
            )
        }))
    }

    fn render_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        match self.active {
            SettingsTab::Accounts => self.accounts_page(window, cx),
            SettingsTab::Sync => self.sync_page(window, cx),
            SettingsTab::Notifications => self.notifications_page(window, cx),
            SettingsTab::Signatures => self.signatures_page(window, cx),
            SettingsTab::Security => self.privacy_page(window, cx),
            SettingsTab::Appearance => self.appearance_page(cx),
            SettingsTab::Ai => self.ai_page(window, cx),
            SettingsTab::Agents => self.advanced_page(window, cx),
            SettingsTab::TempMail => self.tempmail_page(window, cx),
            SettingsTab::Stats => self.stats_page(window, cx),
            SettingsTab::Unsubscribe => self.unsubscribe_page(window, cx),
        }
    }

    fn detail(
        &mut self,
        narrow: bool,
        tool: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = self.snapshot.theme;
        let category = SettingsCategory::for_tab(self.active);
        let title = if tool {
            self.active.route().label(self.snapshot.i18n)
        } else {
            category.label(self.snapshot.i18n)
        };
        let heading = row()
            .justify_between()
            .child(div().text_size(px(FONT_SIZES[6])).child(title))
            .when(self.active == SettingsTab::Accounts, |el| {
                el.children(self.add_account_button(cx))
            });
        let page = div()
            .flex()
            .flex_col()
            .gap(px(SPACING[3]))
            .max_w(px(if tool {
                740.
            } else {
                ui::WORKSPACE_CONTENT_WIDTH
            }))
            .p(px(SPACING[5]))
            .child(heading)
            .when(!tool, |page| page.child(self.sections(category, cx)))
            .child(self.render_page(window, cx));
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .when(narrow && !tool, |panel| {
                panel.child(div().flex().px(px(SPACING[4])).pt(px(SPACING[2])).child(
                    Self::on_control(
                        ui::secondary_labeled_icon(
                            "settings-back",
                            format!("{} · {title}", self.local("返回设置目录", "All settings")),
                            IconName::ChevronLeft,
                            theme,
                        ),
                        |this, window, cx| {
                            this.with_shell(window, cx, |shell, window, cx| {
                                shell.navigate(WorkspaceRoute::SettingsHome, window, cx);
                            });
                        },
                        cx,
                    ),
                ))
            })
            .child(
                ui::scroll::region(
                    ("settings-page", self.active as usize),
                    self.snapshot.i18n.text("native.folder.detailsScroll"),
                    &self.page_scroll_focus,
                    &self.page_scroll,
                    page,
                    theme,
                )
                .flex_1(),
            )
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.snapshot.theme;
        let mut root = div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(rgb(theme.surface));
        if self.snapshot.locked {
            return root;
        }
        if !self.jobs.contains_key("saved-time") {
            self.refresh_last_saved(window, cx);
        }
        let narrow = f32::from(window.viewport_size().width) < 820.;
        let tool = matches!(self.active, SettingsTab::Stats | SettingsTab::Unsubscribe)
            && self.narrow_detail;
        if !tool {
            root = root.child(self.header(narrow, cx));
        }
        if self.service.observe_only() {
            root = root.child(
                self.hint(self.local(
                    "观察模式 · 设置只读",
                    "Observation mode · read-only settings",
                ))
                .px(px(SPACING[4])),
            );
        }
        let mut body = div().flex().flex_1().min_h_0().min_w_0();
        let query = self.search.read(cx).value();
        if !tool && !query.trim().is_empty() {
            body = body.child(
                div()
                    .id("settings-results")
                    .flex_1()
                    .min_w_0()
                    .max_w(px(840.))
                    .overflow_y_scroll()
                    .p(px(SPACING[4]))
                    .child(self.matches(&query, cx)),
            );
        } else {
            if !tool && (!narrow || !self.narrow_detail) {
                let directory = self.category_directory(!narrow, cx).p(px(SPACING[4]));
                body = body.child(
                    ui::scroll::viewport(
                        "settings-nav-scroll",
                        self.snapshot.i18n.text("native.folder.detailsScroll"),
                        &self.directory_focus,
                        &self.directory_scroll,
                        directory,
                        theme,
                    )
                    .bg(rgb(theme.sidebar))
                    .when(narrow, Styled::flex_1)
                    .when(!narrow, |nav| nav.w(px(220.)).flex_shrink_0()),
                );
            }
            if self.narrow_detail || !narrow {
                body = body.child(self.detail(narrow, tool, window, cx));
            }
        }
        root.child(body).children(self.leave_dialog(window, cx))
    }
}
