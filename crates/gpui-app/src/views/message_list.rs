//! 虚拟邮件列表与独立批选。
use super::{
    SettingsTab, WorkspaceRoute,
    shell::{Shell, panel_head},
    shell_data::Refresh,
    ui::{
        self,
        view_state::{self, ListState},
    },
};
use crate::{
    i18n::I18n,
    state::{MailScope, QuickFilter},
    theme::{FONT_SIZES, SPACING},
};
use gpui_kit::{
    Context, Div, IntoElement, ParentElement, Styled, Window, div, prelude::FluentBuilder as _, px,
    rgb, uniform_list,
};

mod batch;
pub(super) mod categories;
mod loading;

/// 距离末尾不足该行数时自动续页。
const AUTO_LOAD_MARGIN: usize = 8;

pub(super) fn mail_date(i18n: I18n, epoch: Option<i64>) -> String {
    epoch
        .and_then(|epoch| chrono::DateTime::from_timestamp(epoch, 0))
        .map(|utc| i18n.date(utc.with_timezone(&chrono::Local).date_naive()))
        .unwrap_or_default()
}

impl Shell {
    pub(super) fn visible_rows(&self) -> Vec<usize> {
        if self.query.search_text().is_some() {
            return (0..self.state.messages.len()).collect();
        }
        self.state
            .messages
            .iter()
            .enumerate()
            .filter_map(|(index, row)| self.query.quick.matches(row).then_some(index))
            .collect()
    }

    pub(super) fn message_list(&self, width: f32, window: &Window, cx: &Context<Self>) -> Div {
        let mut list = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(rgb(self.theme.surface));
        if self.query.scope != MailScope::Outbox {
            list = list.child(self.list_filters(width, window, cx));
        }
        if !self.state.checked.is_empty() {
            list = list.child(self.batch_bar(width, cx));
        }
        if let Some(progress) = self.state.sync.values().next() {
            let mut indicator = div().h(px(3.)).bg(rgb(self.theme.border_soft));
            if let (Some(index), Some(total)) = (progress.folder_index, progress.folder_total)
                && total > 0
            {
                #[allow(clippy::cast_precision_loss)]
                let fraction = (index as f32 / total as f32).clamp(0., 1.);
                indicator = indicator.child(
                    div()
                        .h_full()
                        .w(gpui_kit::relative(fraction))
                        .bg(rgb(self.theme.unread)),
                );
            }
            list = list.child(indicator);
        }
        let outbox = self.query.scope == MailScope::Outbox;
        if outbox {
            return list.child(self.outbox_list(width, window, cx));
        }
        let visible = self.visible_rows();
        let error = self
            .list_error
            .as_ref()
            .or(self.state.navigation_error.as_ref());
        if let Some(error) = error {
            list = list.child(self.list_failure(error, !visible.is_empty(), false, cx));
        }
        if self.list_cancelled && !self.list_pending {
            list = list.child(self.cancelled_list_notice(cx));
            if visible.is_empty() {
                return list;
            }
        }
        if visible.is_empty() {
            match ListState::from_load(
                false,
                self.list_pending || self.navigation_pending,
                error.is_some(),
            ) {
                ListState::Loading => list = list.child(self.mail_list_loading(cx)),
                ListState::Empty => list = list.child(self.list_empty(cx)),
                ListState::Failed | ListState::Content => {}
            }
        } else {
            let shell = cx.weak_entity();
            let total = visible.len();
            list = list.child(
                uniform_list("mail-rows", total, move |range, window, cx| {
                    shell
                        .update(cx, |this, cx| {
                            // 渲染范围接近末尾时自动续页；refresh_data 自带在途与无下一页防重入。
                            if range.end + AUTO_LOAD_MARGIN >= total && this.next_page.is_some() {
                                this.refresh_data(Refresh::Append, window, cx);
                            }
                            visible[range]
                                .iter()
                                .filter_map(|&index| this.state.messages.get(index))
                                .map(|message| this.message_row(message, width, window, cx))
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default()
                })
                .track_scroll(&self.list_scroll)
                .flex_1()
                .min_h_0(),
            );
        }
        if self.list_pending && self.next_page.is_some() && !self.state.messages.is_empty() {
            list = list.child(
                div()
                    .flex_none()
                    .py(px(6.))
                    .flex()
                    .justify_center()
                    .border_t_1()
                    .border_color(rgb(self.theme.border_soft))
                    .text_size(px(FONT_SIZES[1]))
                    .text_color(rgb(self.theme.muted))
                    .child(self.i18n.text("mail.loadingMore")),
            );
        }
        list
    }

    fn list_filters(&self, width: f32, window: &Window, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let width = width - 2. * SPACING[3];
        let searching = self.query.search_text().is_some();
        let has_categories = self.query.scope == MailScope::Inbox;
        let (sort, reserved) = self.list_sort_button(width, window, cx);
        let quick_segment_limit = if searching || has_categories {
            f32::INFINITY
        } else {
            (width - reserved - SPACING[1] - 4.) / 4.
        };
        let quick_row = div()
            .flex()
            .w_full()
            .items_center()
            .gap(px(SPACING[1]))
            .child(self.quick_filters(quick_segment_limit, window, cx));
        let head = panel_head(t)
            .flex_col()
            .items_start()
            .gap(px(SPACING[1]))
            .child(self.search_controls(cx));
        if searching {
            head.child(quick_row)
                .when(has_categories, |head| {
                    head.child(self.category_filters(width, window, cx))
                })
                .child(self.search_results_head(sort))
        } else if has_categories {
            let categories = div().flex_1().min_w_0().child(self.category_filters(
                width - reserved - SPACING[1],
                window,
                cx,
            ));
            #[cfg(feature = "ui-harness")]
            let categories = categories
                .relative()
                .child(crate::harness::measure_polish_target(
                    "mail-list-categories",
                ));
            head.child(quick_row).child(
                div()
                    .flex()
                    .w_full()
                    .items_center()
                    .gap(px(SPACING[1]))
                    .child(categories)
                    .child(sort),
            )
        } else {
            head.child(quick_row.child(sort))
        }
    }

    fn quick_filters(&self, segment_limit: f32, window: &Window, cx: &Context<Self>) -> Div {
        let t = self.theme;
        ui::segmented(t).flex_1().children(
            [
                (QuickFilter::All, "mail.tab.all"),
                (QuickFilter::Unread, "native.ui.unread"),
                (QuickFilter::Starred, "native.ui.starred"),
                (QuickFilter::Attachment, "mail.filterAttachment"),
            ]
            .into_iter()
            .enumerate()
            .map(|(index, (filter, key))| {
                let label = self.i18n.text(key);
                let label_width =
                    categories::label_width(window, label, t.foreground, FONT_SIZES[2]);
                let control = Self::on_control(
                    ui::segment(("quick", index), label, self.query.quick == filter, t)
                        .min_w(px(
                            (label_width.ceil() + 2. * SPACING[2] + 4.).min(segment_limit)
                        ))
                        .flex_1(),
                    move |this, window, cx| {
                        if this.query.quick == filter {
                            return;
                        }
                        if this.query.search_text().is_some() {
                            let mut query = this.query.clone();
                            query.quick = filter;
                            this.set_query(query, window, cx);
                        } else {
                            this.query.quick = filter;
                            this.state.checked.clear();
                            cx.notify();
                        }
                    },
                    cx,
                );
                #[cfg(feature = "ui-harness")]
                let control = control.when(filter == QuickFilter::Starred, |button| {
                    button.relative().child(
                        gpui_kit::canvas(
                            |_, _, _| (),
                            |bounds, (), _, _| {
                                crate::harness::record_polish_target(
                                    "search-starred".to_owned(),
                                    bounds,
                                );
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
                });
                control
            }),
        )
    }

    pub(super) fn list_loading(&self, outbox: bool) -> Div {
        div().p(px(SPACING[4])).child(if outbox {
            self.i18n.text("native.b1.loadOutbox")
        } else {
            self.i18n.text("native.b1.loadMail")
        })
    }

    pub(super) fn list_failure(
        &self,
        error: &str,
        has_rows: bool,
        outbox: bool,
        cx: &Context<Self>,
    ) -> Div {
        let title = if outbox {
            self.i18n.text("native.b1.outboxFailed")
        } else {
            self.i18n.text("native.b1.listFailed")
        };
        let scope = match (outbox, has_rows) {
            (true, true) => self.i18n.text("native.b1.outboxPartial"),
            (true, false) => self.i18n.text("native.b1.outboxUnavailable"),
            (false, true) => self.i18n.text("native.b1.listPartial"),
            (false, false) => self.i18n.text("native.b1.listUnavailable"),
        };
        let error = error.to_owned();
        let failure = view_state::failure(
            title,
            scope,
            [
                self.button(
                    "retry-list",
                    self.i18n.text("native.b1.retry"),
                    false,
                    move |this, window, cx| {
                        if outbox {
                            this.refresh_outbox(window, cx);
                        } else {
                            this.refresh_data(Refresh::Merge, window, cx);
                        }
                    },
                    cx,
                )
                .into_any_element(),
                self.button(
                    "list-error-details",
                    self.i18n.text("native.folder.operationDetails"),
                    false,
                    move |this, window, cx| {
                        this.show_overlay(
                            super::overlays::Overlay::Text(error.clone()),
                            window,
                            cx,
                        );
                    },
                    cx,
                )
                .into_any_element(),
            ],
            self.theme,
        );
        #[cfg(feature = "ui-harness")]
        let failure = crate::harness::control_target("b1-list-failed", failure);
        failure
    }

    fn list_empty(&self, cx: &Context<Self>) -> Div {
        let no_accounts = self.state.accounts.is_empty();
        let filtered = self.query.search_text().is_some() || self.query.quick != QuickFilter::All;
        let (title, reason, label) = if no_accounts {
            (
                self.i18n.text("native.b1.noAccounts"),
                self.i18n.text("native.b1.accountsReason"),
                self.i18n.text("native.b1.addAccount"),
            )
        } else if filtered {
            (
                self.i18n.text("native.b1.noFilteredMail"),
                self.i18n.text("native.b1.noFilterResults"),
                self.i18n.text("native.b1.clearFilters"),
            )
        } else {
            (
                self.i18n.text("native.b1.noMail"),
                self.i18n.text("native.b1.noMailReason"),
                self.i18n.text("native.b1.refreshMail"),
            )
        };
        let action = self.button(
            "list-empty-action",
            label,
            false,
            move |this, window, cx| {
                if no_accounts {
                    this.navigate(WorkspaceRoute::Settings(SettingsTab::Accounts), window, cx);
                } else if filtered {
                    let scope = this.query.scope.clone();
                    this.scope(scope, "", QuickFilter::All, window, cx);
                } else {
                    this.refresh_data(Refresh::Merge, window, cx);
                }
            },
            cx,
        );
        let empty = view_state::empty(title, reason, action.into_any_element(), self.theme);
        #[cfg(feature = "ui-harness")]
        let empty = crate::harness::control_target("b1-list-empty", empty);
        empty
    }
}
