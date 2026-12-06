//! 邮件活动的隔离统计响应。

use super::{MailStatsHeatmapDto, MailStatsOverviewDto, SettingsView, TaskKind};
use crate::views::settings::widgets::Job;
use gpui_kit::Context;
use mailbox_service::stats::{MailStatsDomainDto, MailStatsHeatmapDayDto, MailStatsSenderDto};

impl SettingsView {
    pub(crate) fn harness_b3_stats(&mut self, name: &str, cx: &mut Context<Self>) {
        let main = name.ends_with("-main");
        let error = name.ends_with("-error");
        self.jobs.insert(
            "stats-load",
            if error {
                Job::Failed("Fixture: database query timed out".into())
            } else {
                Job::Done(TaskKind::Read)
            },
        );
        let now = chrono::Local::now();
        let date = now.date_naive();
        let stamp = now.timestamp();
        self.form.stats.overview = (!error).then(|| MailStatsOverviewDto {
            updated_at_epoch: stamp,
            total_inbox: if main { 1468 } else { 0 },
            unread_inbox: if main { 19 } else { 0 },
            last_7d: if main { 34 } else { 0 },
            last_30d: if main { 107 } else { 0 },
            active_days_30d: if main { 12 } else { 0 },
            top_senders: if main {
                vec![
                    MailStatsSenderDto {
                        address: "dispatch@harbor.example.test".into(),
                        display_name: Some("港湾物流 · Dispatch".into()),
                        count: 17,
                        subjects: vec![],
                    },
                    MailStatsSenderDto {
                        address: "insights@northbank.example.test".into(),
                        display_name: Some(
                            "Northbank Operations Research and Regional Support".into(),
                        ),
                        count: 12,
                        subjects: vec![],
                    },
                ]
            } else {
                vec![]
            },
            top_domains: if main {
                vec![MailStatsDomainDto {
                    domain: "harbor.example.test".into(),
                    count: 17,
                }]
            } else {
                vec![]
            },
        });
        self.form.stats.heatmap = (!error).then(|| MailStatsHeatmapDto {
            updated_at_epoch: stamp,
            start_date: (date - chrono::Days::new(29)).to_string(),
            end_date: date.to_string(),
            days: if main {
                [0_u64, 1, 4, 7, 9, 12, 16, 18, 19, 23, 25, 28]
                    .into_iter()
                    .map(|ago| MailStatsHeatmapDayDto {
                        date: (date - chrono::Days::new(ago)).to_string(),
                        count: u32::try_from(ago % 12 + 1).unwrap_or(1),
                    })
                    .collect()
            } else {
                vec![]
            },
            max_count: if main { 12 } else { 0 },
        });
        cx.notify();
    }
}
