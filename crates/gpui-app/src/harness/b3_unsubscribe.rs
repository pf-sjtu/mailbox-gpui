//! 来自多个账户的合成退订候选。

use super::{Job, SettingsView, TaskKind, UnsubJobStatus, UnsubscribeScanStatusDto};
use gpui_kit::{Context, Window};
use mailbox_service::unsubscribe::{UnsubscribeItemDto, UnsubscribeScanResultDto};

impl SettingsView {
    pub(crate) fn harness_b3_unsubscribe(
        &mut self,
        name: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let main = name.ends_with("-main");
        let error = name.ends_with("-error");
        self.jobs.insert("unsub-start", Job::Done(TaskKind::Read));
        self.jobs.insert("unsub-resume", Job::Done(TaskKind::Read));
        self.jobs
            .insert("unsub-exclusion-load", Job::Done(TaskKind::Read));
        self.form.unsubscribe.keyword_ready = true;
        self.set_field("unsub-keywords", "发票, security alert", w, cx);
        self.form.unsubscribe.scan = (main || error).then(|| UnsubscribeScanStatusDto {
            job_id: "fixture-unsubscribe-scan".into(),
            status: if error {
                UnsubJobStatus::Failed
            } else {
                UnsubJobStatus::Succeeded
            },
            phase: "finished".into(),
            message: String::new(),
            current: if main { 58 } else { 0 },
            total: 58,
            error: error.then(|| "Fixture: mailbox scan timed out".into()),
            result: main.then(|| UnsubscribeScanResultDto {
                items: vec![
                    item(
                        1,
                        "物流周报与港区库区服务时间变更 North Pier",
                        "harbor.example.test",
                        0,
                    ),
                    item(
                        2,
                        "Northbank regional operations weekly vendor newsletter",
                        "northbank.example.test",
                        1,
                    ),
                    item(
                        3,
                        "港区仓储新品服务 / Product updates",
                        "harbor.example.test",
                        1,
                    ),
                ],
                scanned: 58,
                keyword_hits: 7,
                excluded: 2,
                missing_body: 4,
                used_llm: false,
            }),
        });
        cx.notify();
    }
}

fn item(id: usize, subject: &str, domain: &str, account: u8) -> UnsubscribeItemDto {
    UnsubscribeItemDto {
        message_id: format!("fixture-unsubscribe-{id}"),
        account_id: format!("fixture-account-{account}"),
        account_email: if account == 0 {
            "work@example.test"
        } else {
            "research@example.test"
        }
        .into(),
        from_address: format!("newsletter@{domain}"),
        from_display_name: None,
        subject: subject.into(),
        date_epoch: Some(chrono::Utc::now().timestamp()),
        service_name: domain.into(),
        unsubscribe_url: format!("https://{domain}/unsubscribe?sample={id}"),
        domain: domain.into(),
        target_domain: domain.into(),
        domain_count_7d: 3,
        source: "header".into(),
        confidence: 1.,
    }
}
