//! 仅显式触发的 AI 生成与任务事件。
use super::shell::Shell;
use gpui_kit::{Context, Window};
use mailbox_service::{
    ai::{ai_cancel, ai_job_status, ai_summarize_message},
    dtos::{AiJobRequestDto, AiSummarizeMessageRequestDto},
};
use uuid::Uuid;

impl Shell {
    pub(super) fn summary_action(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(reading) = &self.reading else {
            return;
        };
        if !self.writable() {
            return;
        }
        if let Some(job_id) = reading.ai_job.clone() {
            self.join(
                self.service
                    .blocking(move || ai_cancel(AiJobRequestDto { job_id })),
                window,
                cx,
                |this, result, _, cx| {
                    if let Err(error) = result {
                        this.report(error, cx);
                    }
                },
            );
            return;
        }
        let generation = self.reader_generation.current();
        let message_id = reading.mail.id.clone();
        self.join(
            self.service.blocking(move || {
                ai_summarize_message(AiSummarizeMessageRequestDto { message_id })
            }),
            window,
            cx,
            move |this, result, window, cx| {
                if !this.reader_generation.accepts(generation) {
                    return;
                }
                match result {
                    Ok(start) => {
                        if let Some(reading) = &mut this.reading {
                            reading.ai_job = Some(start.job_id.clone());
                        }
                        if let Ok(id) = start.job_id.parse() {
                            this.ai_job_changed(id, window, cx);
                        }
                    }
                    Err(error) => this.report(error, cx),
                }
                cx.notify();
            },
        );
    }

    pub(super) fn ai_job_changed(&self, id: Uuid, window: &Window, cx: &Context<Self>) {
        let job_id = id.to_string();
        let summary = self
            .reading
            .as_ref()
            .is_some_and(|reading| reading.ai_job.as_deref() == Some(&job_id));
        let draft = self.composer.ai_job.as_deref() == Some(&job_id);
        if !summary && !draft {
            return;
        }
        self.join(
            self.service
                .blocking(move || ai_job_status(AiJobRequestDto { job_id })),
            window,
            cx,
            move |this, result, _, cx| {
                let Ok(job) = result else {
                    return;
                };
                if matches!(job.status.as_str(), "queued" | "running") {
                    return;
                }
                if let Some(reading) = this
                    .reading
                    .as_mut()
                    .filter(|reading| reading.ai_job.as_deref() == Some(&job.job_id))
                {
                    reading.ai_job = None;
                    reading.manual_summary.clone_from(&job.result);
                }
                if this.composer.ai_job.as_deref() == Some(&job.job_id) {
                    this.composer.ai_job = None;
                    this.composer.ai_preview = job.result;
                }
                if let Some(error) = job.error {
                    this.report(error, cx);
                }
                cx.notify();
            },
        );
    }
}
