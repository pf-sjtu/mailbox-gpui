use super::{
    Pane,
    icons::IconName,
    operations::OutboxRow,
    outbox_rules::{OutboxFilter, OutboxQuery, OutboxSort},
    shell::Shell,
    ui::{
        self,
        context_menu::{Menu, MenuItem},
        state_control,
        view_state::{self, ListState},
    },
};
use crate::theme::{FONT_SIZES, SPACING};
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Stateful, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px,
    rgb,
};
use mailbox_service::message;

#[cfg(feature = "ui-harness")]
mod harness;

impl Shell {
    pub(super) fn outbox_queue_changed(&mut self, window: &Window, cx: &Context<Self>) {
        if self.query.scope == crate::state::MailScope::Outbox {
            self.refresh_outbox(window, cx);
        } else {
            self.refresh_outbox_attention(window, cx);
        }
    }

    pub(super) fn outbox_sort_menu(&self) -> Menu {
        Menu {
            title: self.i18n.text("native.search.sort").to_owned(),
            items: OutboxSort::ALL
                .into_iter()
                .map(|sort| {
                    let item = MenuItem::new(self.i18n.text(sort.label()), move |this, w, cx| {
                        this.outbox_ui.sort = sort;
                        this.persist_native(w, cx);
                        cx.notify();
                    });
                    if sort == self.outbox_ui.sort {
                        item.icon(IconName::Check)
                    } else {
                        item
                    }
                })
                .collect(),
        }
    }
    pub(super) fn refresh_outbox_attention(&self, window: &Window, cx: &Context<Self>) {
        let accounts: Vec<_> = self
            .state
            .accounts
            .iter()
            .filter_map(|entry| entry.account_id.parse::<uuid::Uuid>().ok())
            .collect();
        let epoch = self.privacy_generation.current();
        self.task(
            async move {
                let mut count = 0;
                for account in accounts {
                    let rows = message::active_outbox_list(account).await?;
                    count += rows
                        .iter()
                        .filter(|row| {
                            matches!(row.status.as_str(), "failed" | "needs_verification")
                        })
                        .count();
                }
                Ok::<_, mailbox_core::AppError>(count)
            },
            window,
            cx,
            move |this, result, _, cx| {
                if this.privacy_generation.accepts(epoch)
                    && this.query.scope != crate::state::MailScope::Outbox
                    && let Ok(count) = result
                {
                    this.outbox_ui.attention = count;
                    cx.notify();
                }
            },
        );
    }

    #[allow(clippy::too_many_lines, reason = "按视觉顺序声明搜索、筛选和分组列表")]
    pub(super) fn outbox_list(&self, width: f32, window: &Window, cx: &Context<Self>) -> Div {
        let query = OutboxQuery::parse(self.query.search_text().unwrap_or_default());
        let matched: Vec<_> = self
            .outbox
            .iter()
            .filter(|row| query.matches(row))
            .collect();
        let mut visible: Vec<_> = matched
            .iter()
            .copied()
            .filter(|row| self.outbox_ui.filter.matches(row))
            .collect();
        visible.sort_by(|left, right| self.outbox_ui.sort.compare(left, right));
        let (sort, _) = self.list_sort_button(width, window, cx);
        let filters = div()
            .flex()
            .flex_wrap()
            .flex_1()
            .min_w_0()
            .gap(px(SPACING[1]))
            .children(OutboxFilter::ALL.into_iter().map(|filter| {
                let count = matched.iter().filter(|row| filter.matches(row)).count();
                let text = format!("{} {count}", self.i18n.text(filter.label()));
                let control = ui::chip(
                    filter.label(),
                    text,
                    filter == self.outbox_ui.filter,
                    self.theme,
                );
                let control = Self::on_control(
                    control,
                    move |this, _, cx| {
                        this.outbox_ui.filter = filter;
                        this.outbox_ui.checked.clear();
                        this.outbox_ui.selected = None;
                        cx.notify();
                    },
                    cx,
                );
                #[cfg(feature = "ui-harness")]
                let control = crate::harness::control_target(filter.label(), control);
                control
            }));
        let rows = div()
            .id("outbox-rows")
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .children(
                [(false, "outbox.sendingGroup"), (true, "outbox.syncGroup")]
                    .into_iter()
                    .filter_map(|(sync, title)| {
                        let group: Vec<_> = visible
                            .iter()
                            .copied()
                            .filter(|row| row.is_sync() == sync)
                            .collect();
                        if group.is_empty() {
                            return None;
                        }
                        Some(
                            div()
                                .min_w_0()
                                .child(
                                    div()
                                        .px(px(SPACING[4]))
                                        .py(px(SPACING[2]))
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(self.theme.muted))
                                        .child(self.i18n.text(title)),
                                )
                                .children(group.into_iter().map(|row| self.outbox_row(row, cx))),
                        )
                    }),
            );
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(
                div()
                    .px(px(SPACING[2]))
                    .pt(px(SPACING[2]))
                    .child(self.search_input(!self.search.read(cx).value().is_empty(), cx)),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(4.))
                    .p(px(SPACING[2]))
                    .child(filters)
                    .child(sort),
            )
            .when(!query.unsupported.is_empty(), |pane| {
                pane.child(
                    div()
                        .text_sm()
                        .whitespace_normal()
                        .px(px(SPACING[3]))
                        .text_color(rgb(self.theme.danger))
                        .child(
                            self.i18n
                                .text("outbox.unsupportedOperator")
                                .replace("{operators}", &query.unsupported.join(", ")),
                        ),
                )
            })
            .when(!self.outbox_ui.checked.is_empty(), |pane| {
                pane.child(self.outbox_batch_bar(cx))
            })
            .when_some(self.list_error.as_ref(), |pane, error| {
                pane.child(self.list_failure(error, !visible.is_empty(), true, cx))
            })
            .children(
                match ListState::from_load(
                    !visible.is_empty(),
                    self.list_pending,
                    self.list_error.is_some(),
                ) {
                    ListState::Content => Some(rows.into_any_element()),
                    ListState::Failed => None,
                    ListState::Loading => Some(self.list_loading(true).into_any_element()),
                    ListState::Empty => Some(self.outbox_empty(cx).into_any_element()),
                },
            )
    }

    fn outbox_empty(&self, cx: &Context<Self>) -> Div {
        let filtered =
            self.query.search_text().is_some() || self.outbox_ui.filter != OutboxFilter::All;
        let (reason, label) = if filtered {
            ("outbox.emptyFiltered", "outbox.clearFilters")
        } else {
            ("outbox.emptyQueue", "outbox.refreshQueue")
        };
        let action = self.button(
            "outbox-empty-action",
            self.i18n.text(label),
            false,
            move |this, window, cx| {
                if filtered {
                    this.outbox_ui.filter = OutboxFilter::All;
                    this.scope(
                        crate::state::MailScope::Outbox,
                        "",
                        crate::state::QuickFilter::All,
                        window,
                        cx,
                    );
                } else {
                    this.refresh_outbox(window, cx);
                }
            },
            cx,
        );
        view_state::empty(
            self.i18n.text("outbox.noMatches"),
            self.i18n.text(reason),
            action.into_any_element(),
            self.theme,
        )
    }

    #[allow(clippy::too_many_lines, reason = "声明同一队列行的布局和点击交互")]
    fn outbox_row(&self, row: &OutboxRow, cx: &Context<Self>) -> Stateful<Div> {
        let opened = self.outbox_ui.selected.as_deref() == Some(&row.id);
        let checked = self.outbox_ui.checked.contains(&row.id);
        let theme = self.theme;
        let open_id = row.id.clone();
        let menu_id = row.id.clone();
        let check_id = row.id.clone();
        let subject = row
            .subject
            .as_deref()
            .filter(|subject| !subject.trim().is_empty())
            .unwrap_or_else(|| self.i18n.text("mail.noSubject"))
            .to_owned();
        let label = format!(
            "{} · {}",
            row.account_label,
            self.outbox_operation_label(row)
        );
        let toggle = Self::on_control(
            state_control::checkbox(
                format!("outbox-check-{}", row.id),
                self.i18n.text("outbox.select"),
                checked,
                theme,
            ),
            move |this, _, cx| {
                if !this.outbox_ui.checked.remove(&check_id) {
                    this.outbox_ui.checked.insert(check_id.clone());
                }
                cx.stop_propagation();
                cx.notify();
            },
            cx,
        );
        div()
            .id(format!("outbox-row-{}", row.id))
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .border_b_1()
            .border_color(rgb(theme.border_soft))
            .p(px(SPACING[2]))
            .gap(px(SPACING[2]))
            .cursor_pointer()
            .aria_selected(opened || checked)
            .when(opened || checked, |el| el.bg(rgb(theme.selected)))
            .hover(|style| style.bg(rgb(theme.surface_raised)))
            .child(toggle)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(3.))
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(subject),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .text_size(px(FONT_SIZES[1]))
                            .text_color(rgb(theme.muted))
                            .child(div().flex_1().min_w_0().truncate().child(label))
                            .child(
                                div().flex_shrink_0().child(super::message_list::mail_date(
                                    self.i18n,
                                    Some(row.epoch),
                                )),
                            ),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(FONT_SIZES[1]))
                            .text_color(rgb(if row.needs_attention() {
                                theme.danger
                            } else {
                                theme.muted
                            }))
                            .child(self.i18n.text(row.status_label())),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.outbox_ui.selected = Some(open_id.clone());
                this.outbox_ui.show_code = false;
                this.layout.narrow = Pane::Reader;
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &gpui_kit::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.open_outbox_menu(&menu_id, event.position, window, cx);
                }),
            )
            .when(cfg!(feature = "ui-harness"), |element| {
                #[cfg(feature = "ui-harness")]
                {
                    let id = format!("outbox-row-{}", row.id);
                    element.relative().child(
                        gpui_kit::canvas(
                            |_, _, _| (),
                            move |bounds, (), _, _| {
                                crate::harness::record_polish_target(id.clone(), bounds);
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
                }
                #[cfg(not(feature = "ui-harness"))]
                {
                    element
                }
            })
    }
}
