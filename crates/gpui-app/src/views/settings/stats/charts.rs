//! 邮件活动日期和发件人结果。
use super::{Job, SettingsView, column, heat_level, row};
use crate::views::{
    ui::{self, view_state},
    workspaces::row_target::{self, ToolObject, ToolRowScope, ToolTarget},
};
use gpui_kit::{
    Context, Div, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div, px, rgb,
};
use mailbox_service::stats::MailStatsSenderDto;

impl SettingsView {
    #[expect(
        clippy::too_many_lines,
        reason = "视图按阅读顺序声明控件、状态和对应动作"
    )]
    pub(super) fn heatmap(&self, cx: &Context<Self>) -> Div {
        let Some(heatmap) = &self.form.stats.heatmap else {
            return self.feedback("stats-load");
        };
        let end = chrono::DateTime::from_timestamp(heatmap.updated_at_epoch, 0).map_or_else(
            || chrono::Local::now().date_naive(),
            |time| time.with_timezone(&chrono::Local).date_naive(),
        );
        let days = super::super::logic::calendar_days(
            end,
            heatmap.days.iter().filter_map(|day| {
                chrono::NaiveDate::parse_from_str(&day.date, "%Y-%m-%d")
                    .ok()
                    .map(|date| (date, day.count))
            }),
        );
        let max = days.iter().map(|(_, count)| *count).max().unwrap_or(0);
        let mut body = column();
        if max == 0 {
            body = body.child(
                row()
                    .child(
                        self.hint(
                            self.snapshot
                                .i18n
                                .text("native.b3.noMailInTheLast30DaysLocal"),
                        ),
                    )
                    .child(
                        self.button(
                            "stats-toggle-empty-dates",
                            if self.form.stats.show_empty_dates {
                                self.snapshot.i18n.text("native.b3.hideDates")
                            } else {
                                self.snapshot.i18n.text("native.b3.showDates")
                            },
                            false,
                            |this, _, _| {
                                this.form.stats.show_empty_dates =
                                    !this.form.stats.show_empty_dates;
                            },
                            cx,
                        )
                        .aria_expanded(self.form.stats.show_empty_dates),
                    ),
            );
            if !self.form.stats.show_empty_dates {
                return body;
            }
        }
        for (week, days) in days.chunks(7).enumerate() {
            body = body.child(
                row().children(days.iter().enumerate().map(|(i, (day, count))| {
                    let date = day.to_string();
                    let level = heat_level(*count, max);
                    let theme = self.snapshot.theme;
                    let (bar, bg) = theme
                        .importance(usize::from(level))
                        .unwrap_or((theme.border, theme.surface));
                    let short_date = day.format("%m-%d");
                    let target = ToolTarget::new(ToolObject::ActivityDay, date.clone(), None);
                    let current = self.form.stats.requested_date.as_ref() == Some(&date);
                    let scope = ToolRowScope {
                        trigger: target.clone(),
                        selected: current.then_some(target).into_iter().collect(),
                    };
                    let button = SettingsView::on_control(
                        ui::segment(
                            ("mail-heat", week * 7 + i),
                            format!("{short_date} · {count}"),
                            current,
                            theme,
                        ),
                        move |this, w, cx| this.load_stats_day(date.clone(), w, cx),
                        cx,
                    )
                    .min_w(px(80.))
                    .bg(rgb(bg))
                    .text_color(rgb(theme.foreground))
                    .border_l_2()
                    .border_color(rgb(bar));
                    row_target::anchor(div().child(button), &scope)
                })),
            );
        }
        if let Some(data) = &self.form.stats.day {
            body = body.child(
                div()
                    .child(data.date.clone())
                    .child(self.senders(&data.senders)),
            );
        } else if let Some(date) = &self.form.stats.requested_date {
            body = body.child(
                if matches!(self.jobs.get("stats-day"), Some(Job::Failed(_))) {
                    let date = date.clone();
                    view_state::failure(
                        self.snapshot
                            .i18n
                            .text("native.b3.couldntLoadDailyActivity"),
                        date.clone(),
                        [self
                            .button(
                                "stats-retry-day",
                                self.snapshot.i18n.text("nav.smartFolderRetry"),
                                false,
                                move |this, w, cx| this.load_stats_day(date.clone(), w, cx),
                                cx,
                            )
                            .into_any_element()],
                        self.snapshot.theme,
                    )
                } else {
                    self.hint(date.clone())
                },
            );
        }
        body
    }

    pub(super) fn senders(&self, data: &[MailStatsSenderDto]) -> Div {
        if data.is_empty() {
            return self.hint(self.local("此范围暂无发件人", "No senders in this range"));
        }
        div().children(data.iter().map(|entry| {
            let name = entry
                .display_name
                .as_deref()
                .filter(|name| !name.is_empty())
                .unwrap_or(&entry.address);
            let scope = ToolRowScope::single(ToolTarget::new(
                ToolObject::ActivitySender,
                entry.address.clone(),
                self.form.stats.requested_date.clone(),
            ));
            row_target::anchor(
                self.hint(if name == entry.address {
                    format!("{name} · {}", entry.count)
                } else {
                    format!("{name} <{}> · {}", entry.address, entry.count)
                })
                .truncate(),
                &scope,
            )
        }))
    }
}
