mod charts;

#[cfg(feature = "ui-harness")]
#[path = "../../harness/b3_stats.rs"]
mod b3_fixture;

use super::{
    SettingsView,
    logic::heat_level,
    widgets::{Job, TaskKind, column, row},
};
use crate::views::{
    ui::{
        feedback::{TaskProgress, long_task},
        view_state,
    },
    workspaces::row_target::{self, ToolObject, ToolRowScope, ToolTarget},
};
use gpui_kit::{Context, Div, IntoElement, ParentElement, Styled, Window, div, px};
use mailbox_service::stats::{
    MailStatsDayRequestDto, MailStatsDaySendersDto, MailStatsHeatmapDto, MailStatsOverviewDto,
    mail_stats_cancel, mail_stats_day_senders, mail_stats_heatmap, mail_stats_overview,
};
use std::time::{Duration, Instant};
use uuid::Uuid;

#[derive(Default)]
pub(super) struct Stats {
    overview: Option<MailStatsOverviewDto>,
    heatmap: Option<MailStatsHeatmapDto>,
    day: Option<MailStatsDaySendersDto>,
    requested_date: Option<String>,
    overview_ids: Option<(Uuid, Uuid)>,
    day_id: Option<Uuid>,
    elapsed_since: Option<Instant>,
    elapsed_tick: Option<gpui_kit::Task<()>>,
    show_empty_dates: bool,
}

impl SettingsView {
    fn load_stats(&mut self, refresh: bool, w: &Window, cx: &Context<Self>) {
        if self.busy("stats-load") || self.busy("stats-cancel") {
            return;
        }
        self.start_stats_clock(w, cx);
        let (overview_id, heat_id) = (Uuid::new_v4(), Uuid::new_v4());
        self.form.stats.overview_ids = Some((overview_id, heat_id));
        self.run(
            "stats-load",
            TaskKind::Read,
            async move {
                tokio::try_join!(
                    mail_stats_overview(Some(refresh), Some(overview_id)),
                    mail_stats_heatmap(Some(refresh), Some(heat_id))
                )
            },
            w,
            cx,
            |this, (overview, heatmap), _, _| {
                this.form.stats.overview_ids = None;
                this.form.stats.overview = Some(overview);
                this.form.stats.heatmap = Some(heatmap);
            },
        );
    }

    fn load_stats_day(&mut self, date: String, w: &Window, cx: &Context<Self>) {
        if self.busy("stats-cancel") {
            return;
        }
        self.start_stats_clock(w, cx);
        let old = self
            .form
            .stats
            .day_id
            .take()
            .filter(|_| self.busy("stats-day"));
        self.jobs.remove("stats-day");
        let id = Uuid::new_v4();
        self.form.stats.day_id = Some(id);
        self.form.stats.requested_date = Some(date.clone());
        self.form.stats.day = None;
        self.run(
            "stats-day",
            TaskKind::Read,
            async move {
                if let Some(old) = old {
                    mail_stats_cancel(old).await?;
                }
                mail_stats_day_senders(MailStatsDayRequestDto { date, limit: 15 }, Some(id)).await
            },
            w,
            cx,
            move |this, value, _, _| {
                if this.form.stats.day_id == Some(id) {
                    this.form.stats.day_id = None;
                    this.form.stats.day = Some(value);
                }
            },
        );
    }

    fn start_stats_clock(&mut self, w: &Window, cx: &Context<Self>) {
        if self.form.stats.elapsed_tick.is_some() {
            return;
        }
        self.form.stats.elapsed_since = Some(Instant::now());
        let executor = cx.background_executor().clone();
        self.form.stats.elapsed_tick = Some(cx.spawn_in(w, async move |weak, cx| {
            loop {
                executor.timer(Duration::from_secs(1)).await;
                let active = weak.update_in(cx, |this, _, cx| {
                    let active = this.busy("stats-load") || this.busy("stats-day");
                    if active {
                        cx.notify();
                    } else {
                        this.form.stats.elapsed_tick = None;
                        this.form.stats.elapsed_since = None;
                    }
                    active
                });
                if !active.unwrap_or(false) {
                    break;
                }
            }
        }));
    }

    fn cancel_stats(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let mut ids = Vec::new();
        if self.busy("stats-load")
            && let Some((overview, heatmap)) = self.form.stats.overview_ids.take()
        {
            ids.extend([overview, heatmap]);
        }
        if self.busy("stats-day")
            && let Some(day) = self.form.stats.day_id.take()
        {
            ids.push(day);
        }
        if ids.is_empty() {
            return;
        }
        self.run("stats-cancel", TaskKind::Read, async move {
            for id in ids { mail_stats_cancel(id).await?; }
            Ok(())
        }, w, cx, |this, (), _, _| {
            for key in ["stats-day", "stats-load"] {
                if matches!(this.jobs.get(key), Some(super::widgets::Job::Failed(error)) if error == "STATS_REQUEST_CANCELLED") {
                    this.jobs.insert(key, super::widgets::Job::Done(TaskKind::Read));
                }
            }
        });
    }

    #[expect(
        clippy::too_many_lines,
        reason = "视图按阅读顺序声明控件、状态和对应动作"
    )]
    pub(super) fn stats_page(&mut self, w: &Window, cx: &Context<Self>) -> Div {
        if !self.jobs.contains_key("stats-load") {
            self.load_stats(false, w, cx);
        }
        let refresh = || {
            self.button(
                "stats-refresh",
                self.local("刷新统计", "Refresh statistics"),
                true,
                |this, w, cx| this.load_stats(true, w, cx),
                cx,
            )
        };
        let has_local_messages = self
            .form
            .stats
            .overview
            .as_ref()
            .is_some_and(|stats| stats.total_inbox > 0);
        let state = view_state::ListState::from_load(
            has_local_messages,
            self.busy("stats-load"),
            matches!(self.jobs.get("stats-load"), Some(Job::Failed(_))),
        );
        match state {
            view_state::ListState::Failed => {
                return view_state::failure(
                    self.snapshot.i18n.text("native.b3.couldntLoadMailActivity"),
                    self.snapshot
                        .i18n
                        .text("native.b3.noActivityStatisticsAreAvailableYourMailList"),
                    [refresh().into_any_element()],
                    self.snapshot.theme,
                );
            }
            view_state::ListState::Empty => {
                let action = refresh().into_any_element();
                #[cfg(feature = "ui-harness")]
                let action = crate::harness::control_target("b3-activity-empty-action", action)
                    .into_any_element();
                return view_state::empty(
                    self.snapshot.i18n.text("native.b3.noMailActivityHere"),
                    self.snapshot
                        .i18n
                        .text(if self.form.stats.overview.is_some() {
                            "native.b3.noInboxMailHasBeenSyncedLocally"
                        } else {
                            "native.b3.refreshToSeeActivityFromLocalInboxRecords"
                        }),
                    action,
                    self.snapshot.theme,
                );
            }
            view_state::ListState::Loading | view_state::ListState::Content => {}
        }
        let mut controls = row().child(refresh());
        if self.busy("stats-load") || self.busy("stats-day") {
            let cancel = self.button(
                "stats-cancel-btn",
                self.local("取消查询", "Cancel queries"),
                false,
                Self::cancel_stats,
                cx,
            );
            controls = controls.child(long_task(
                self.snapshot.i18n.text("native.b1.statisticsRunning"),
                self.form
                    .stats
                    .elapsed_since
                    .map_or(Duration::ZERO, |since| since.elapsed()),
                TaskProgress::new(0, None),
                cancel.into_any_element(),
                self.snapshot.theme,
            ));
        }
        let mut metrics = column()
            .child(controls)
            .child(self.feedback("stats-cancel"));
        let mut ranks = column();
        if let Some(stats) = &self.form.stats.overview {
            metrics = metrics.child(
                row()
                    .child(self.metric(
                        self.snapshot.i18n.text("native.b3.totalReceivedLocally"),
                        stats.total_inbox,
                    ))
                    .child(self.metric(self.local("未读", "Unread"), stats.unread_inbox))
                    .child(self.metric(self.local("近 7 日", "Last 7 days"), stats.last_7d))
                    .child(self.metric(
                        self.snapshot.i18n.text("native.b3.receivedInLast30Days"),
                        stats.last_30d,
                    ))
                    .child(self.metric(
                        self.local("30 日活跃天数", "Active days in last 30"),
                        u64::from(stats.active_days_30d),
                    )),
            );
            if let Some(time) = chrono::DateTime::from_timestamp(stats.updated_at_epoch, 0) {
                metrics = metrics.child(self.hint(format!(
                    "{} {}",
                    self.local("更新于", "Updated"),
                    time.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M")
                )));
            }
            ranks = ranks
                .child(
                    div()
                        .child(self.local("近 30 日发件人", "Top senders in last 30 days"))
                        .child(self.senders(&stats.top_senders)),
                )
                .child(
                    div()
                        .child(self.local("近 30 日域名", "Top domains in last 30 days"))
                        .children(stats.top_domains.iter().map(|entry| {
                            let scope = ToolRowScope::single(ToolTarget::new(
                                ToolObject::ActivityDomain,
                                entry.domain.clone(),
                                None,
                            ));
                            row_target::anchor(
                                self.hint(format!("{} · {}", entry.domain, entry.count))
                                    .truncate(),
                                &scope,
                            )
                        })),
                );
        }
        let has_recent_messages = self
            .form
            .stats
            .overview
            .as_ref()
            .is_some_and(|stats| stats.last_30d > 0);
        column()
            .child(
                self.setting_card(
                    "stats-load",
                    self.local("收件概览", "Inbox overview"),
                    self.snapshot
                        .i18n
                        .text("native.b3.totalsCoverLocalInboxRecordsRecentFiguresUse"),
                    metrics,
                ),
            )
            .children(has_local_messages.then(|| {
                self.setting_card(
                    "stats-day",
                    self.local("近 30 日收信热力图", "30-day inbox heatmap"),
                    self.local(
                        "选择一个日期查看当日发件人。",
                        "Select a date to see its top senders.",
                    ),
                    self.heatmap(cx),
                )
            }))
            .children(has_recent_messages.then(|| {
                self.setting_card(
                    "stats-rankings",
                    self.local("发件人和域名排行", "Sender and domain rankings"),
                    "",
                    ranks,
                )
            }))
    }

    fn metric(&self, label: &'static str, value: u64) -> Div {
        div()
            .flex()
            .flex_col()
            .p(px(10.))
            .min_w(px(105.))
            .child(div().text_size(px(24.)).child(value.to_string()))
            .child(self.hint(label))
    }
}
