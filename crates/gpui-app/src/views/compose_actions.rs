//! 草稿保存、持久发送与撰写附件选择。

use super::{
    compose::{ComposeMode, Next},
    operations::Undo,
    shell::Shell,
    tr,
};
use gpui_kit::{Context, Window};
use mailbox_service::{
    dtos::ComposeScheduleRequestDto,
    message::{
        self, ComposeSendUndoableRequestDto, RestoredAttachmentPayload,
        compose_attachment::{
            compose_attachment_release,
            picker::{
                PickAttachmentsRequest, PickedAttachment, compose_attachment_cancel_pick,
                compose_attachment_pick,
            },
        },
    },
};
use std::time::Duration;
use uuid::Uuid;

pub(super) enum SendMode {
    Now,
    Undo,
    At(i64),
}

impl Shell {
    pub(super) fn compose_changed(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.composer.is_open() {
            return;
        }
        self.composer.revision = self.composer.revision.wrapping_add(1);
        self.composer.dirty = true;
        self.compose_lifecycle(cx);
        let session = self.composer.session;
        let revision = self.composer.revision;
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |weak, cx| {
            executor.timer(Duration::from_secs(2)).await;
            let _ = weak.update_in(cx, |this, w, cx| {
                if !this.locked
                    && this.composer.session == session
                    && this.composer.revision == revision
                {
                    this.save_draft(w, cx);
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn compose_lifecycle(&self, cx: &Context<Self>) {
        let _ = mailbox_service::tray::workspace_lifecycle_set(self.composer.protected(cx), None);
    }

    pub(super) fn save_draft(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.writable()
            || self.composer.saving
            || self.composer.sending
            || self.composer.pick.is_some()
        {
            return;
        }
        if !self.composer.dirty && self.composer.draft.is_some() {
            if self.composer.next.is_some() {
                let executor = cx.background_executor().clone();
                cx.spawn_in(window, async move |weak, cx| {
                    executor.timer(Duration::ZERO).await;
                    let _ = weak.update_in(cx, super::shell::Shell::proceed_switch);
                })
                .detach();
            }
            return;
        }
        let Some(request) = self.composer.request(cx) else {
            return;
        };
        let (session, revision) = (self.composer.session, self.composer.revision);
        self.composer.saving = true;
        self.compose_lifecycle(cx);
        self.join(
            self.service
                .blocking(move || message::compose_save_draft(request)),
            window,
            cx,
            move |this, result, window, cx| {
                if this.composer.session != session {
                    return;
                }
                this.composer.saving = false;
                match result {
                    Ok(saved) => {
                        this.composer.draft = Some(saved.draft_message_id);
                        this.composer.dirty = this.composer.revision != revision;
                        this.composer.notice =
                            Some(tr(this.i18n, "草稿已保存", "Draft saved").to_owned());
                        if this.composer.dirty {
                            this.save_draft(window, cx);
                        } else {
                            this.proceed_switch(window, cx);
                        }
                    }
                    Err(error) => this.composer.notice = Some(error),
                }
                this.compose_lifecycle(cx);
                cx.notify();
            },
        );
        cx.notify();
    }

    pub(super) fn clear_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pick = self.composer.pick.take();
        let staged: Vec<_> = self
            .composer
            .attachments
            .iter()
            .map(|a| a.staged_id)
            .collect();
        drop(self.service.blocking(move || {
            if let Some(pick) = pick {
                let _ = compose_attachment_cancel_pick(pick);
            }
            for id in staged {
                let _ = compose_attachment_release(id);
            }
        }));
        self.composer.clear(window, cx);
        self.compose_lifecycle(cx);
        cx.notify();
    }

    pub(super) fn send_draft(&mut self, mode: SendMode, window: &Window, cx: &mut Context<Self>) {
        if !self.writable()
            || self.composer.saving
            || self.composer.sending
            || self.composer.pick.is_some()
        {
            return;
        }
        let Some(request) = self.composer.request(cx) else {
            return;
        };
        if request.to.is_empty() {
            self.composer.notice =
                Some(tr(self.i18n, "请输入收件人", "Enter a recipient").to_owned());
            cx.notify();
            return;
        }
        self.composer.sending = true;
        self.compose_lifecycle(cx);
        let session = self.composer.session;
        self.task(
            async move {
                match mode {
                    SendMode::Now => {
                        let sent = message::compose_send(request).await?;
                        Ok((sent.sent_copy_error, None, sent.receipt_id))
                    }
                    SendMode::Undo => tokio::task::spawn_blocking(move || {
                        message::compose_send_with_undo(ComposeSendUndoableRequestDto {
                            draft: request,
                            grace_secs: Some(12),
                        })
                    })
                    .await
                    .map_err(|e| e.to_string())?
                    .map(|job| (None, Some((job.scheduled_send_id, true)), None)),
                    SendMode::At(epoch) => tokio::task::spawn_blocking(move || {
                        message::compose_schedule(ComposeScheduleRequestDto {
                            draft: request,
                            scheduled_at_epoch_secs: epoch,
                        })
                    })
                    .await
                    .map_err(|e| e.to_string())?
                    .map(|job| (None, Some((job.scheduled_send_id, false)), None)),
                }
            },
            window,
            cx,
            move |this, result, window, cx| {
                if this.composer.session != session {
                    return;
                }
                this.composer.sending = false;
                match result {
                    Ok((copy_error, schedule, receipt)) => {
                        if let Some(id) = receipt {
                            drop(
                                this.service
                                    .blocking(move || message::compose_ack_send_receipt(&id)),
                            );
                        }
                        this.clear_composer(window, cx);
                        let (text, undo) = match schedule {
                            Some((id, true)) => (
                                tr(this.i18n, "待发送", "Sending shortly"),
                                vec![Undo::DelayedSend(id)],
                            ),
                            Some((_, false)) => {
                                (tr(this.i18n, "已安排定时发送", "Scheduled"), Vec::new())
                            }
                            None => (tr(this.i18n, "已发送", "Sent"), Vec::new()),
                        };
                        this.set_feedback(
                            text.to_owned(),
                            copy_error.into_iter().collect(),
                            undo,
                            window,
                            cx,
                        );
                        this.refresh_navigation(window, cx);
                    }
                    Err(error) => this.composer.notice = Some(error),
                }
                this.compose_lifecycle(cx);
                cx.notify();
            },
        );
        cx.notify();
    }

    pub(crate) fn resume_draft(
        &mut self,
        account: String,
        id: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.writable() || self.composer.is_open() {
            return;
        }
        let (Ok(account_id), Ok(draft_id)) = (account.parse(), id.parse()) else {
            return;
        };
        let session = self.composer.session;
        self.task(
            message::compose_resume_draft(account_id, draft_id, Some(true)),
            window,
            cx,
            move |this, result, w, cx| {
                let resumed = match result {
                    Ok(resumed) => resumed,
                    Err(error) => {
                        this.report(error.to_string(), cx);
                        return;
                    }
                };
                let draft = resumed.draft;
                let mut attachments: Vec<_> = draft
                    .attachments
                    .into_iter()
                    .filter_map(|a| {
                        if let RestoredAttachmentPayload::Staged { staged_id } = a.payload {
                            Some(PickedAttachment {
                                filename: a.filename,
                                size: a.size,
                                mime_type: a.mime_type,
                                staged_id,
                            })
                        } else {
                            None
                        }
                    })
                    .collect();
                if this.composer.session != session || this.composer.is_open() {
                    drop(this.service.blocking(move || {
                        for a in attachments {
                            let _ = compose_attachment_release(a.staged_id);
                        }
                    }));
                    return;
                }
                let contacts = |rows: Vec<mailbox_core::EmailAddress>| {
                    rows.into_iter()
                        .map(|e| e.address)
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                for (field, value) in [
                    (&this.composer.to, contacts(draft.to)),
                    (&this.composer.cc, contacts(draft.cc)),
                    (&this.composer.bcc, contacts(draft.bcc)),
                    (&this.composer.subject, draft.subject),
                ] {
                    field.update(cx, |input, cx| input.set_value(value, w, cx));
                }
                let mut body = draft.body;
                if let Some(edit) = resumed.compose_edit {
                    this.composer.include_quote = edit.include_quoted_text;
                    if edit.include_quoted_text
                        && let Some(text) = body.strip_suffix(&edit.quoted_suffix)
                    {
                        let length = text.len();
                        body.truncate(length);
                    }
                    this.composer.quoted = edit.quoted_suffix;
                }
                this.composer
                    .body
                    .update(cx, |input, cx| input.set_value(body, w, cx));
                this.composer.account = Some(account);
                this.composer.identity = resumed.identity_id.map(|id| id.to_string());
                this.composer.draft = Some(draft.draft_message_id.to_string());
                this.composer.attachments.append(&mut attachments);
                this.restore_editor(cx);
                this.compose_catalogs(w, cx);
            },
        );
    }

    pub(super) fn select_attachments(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.writable() || self.composer.sending || self.composer.saving {
            return;
        }
        if let Some(job_id) = self.composer.pick {
            drop(self.service.blocking(move || {
                let _ = compose_attachment_cancel_pick(job_id);
            }));
            return;
        }
        let job_id = Uuid::new_v4();
        let session = self.composer.session;
        let epoch = self.privacy_generation.current();
        let request = PickAttachmentsRequest {
            job_id,
            remaining_bytes: (25_usize * 1024 * 1024)
                .saturating_sub(self.composer.attachments.iter().map(|a| a.size).sum()),
            title: tr(self.i18n, "选择附件", "Choose attachments").to_owned(),
        };
        self.composer.pick = Some(job_id);
        self.compose_lifecycle(cx);
        let host = self.service.host().clone();
        let service = self.service.clone();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let job = self
            .service
            .run(async move { compose_attachment_pick(&host, request, tx).await });
        cx.spawn_in(window, async move |weak, cx| {
            while let Some(progress) = rx.recv().await {
                let _ = weak.update_in(cx, |this, _, cx| {
                    if this.composer.session == session && this.privacy_generation.accepts(epoch) {
                        this.composer.pick_status = Some(format!(
                            "{} · {} / {} B",
                            progress.filename, progress.uploaded, progress.size
                        ));
                        cx.notify();
                    }
                });
            }
            if let Ok(result) = job.await {
                let mut purged = Vec::new();
                let mut result = Some(result);
                let _ = weak.update_in(cx, |this, w, cx| {
                    if this.composer.session != session || !this.privacy_generation.accepts(epoch) {
                        return;
                    }
                    this.composer.pick = None;
                    this.composer.pick_status = None;
                    match result.take() {
                        Some(Ok(items)) => {
                            this.composer.notice = Some(
                                items
                                    .rejected
                                    .into_iter()
                                    .map(|a| format!("{} · {}", a.filename, a.reason))
                                    .collect::<Vec<_>>()
                                    .join("\n"),
                            )
                            .filter(|s| !s.is_empty());
                            if !items.attachments.is_empty() {
                                this.composer.attachments.extend(items.attachments);
                                this.compose_changed(w, cx);
                            }
                        }
                        Some(Err(error)) => this.composer.notice = Some(error.message),
                        None => {}
                    }
                    this.compose_lifecycle(cx);
                    cx.notify();
                });
                if let Some(Ok(items)) = result {
                    purged.extend(items.attachments.into_iter().map(|a| a.staged_id));
                }
                if !purged.is_empty() {
                    drop(service.blocking(move || {
                        for id in purged {
                            let _ = compose_attachment_release(id);
                        }
                    }));
                }
            }
        })
        .detach();
        cx.notify();
    }

    pub(super) fn remove_attachment(&mut self, id: Uuid, window: &Window, cx: &mut Context<Self>) {
        if self.composer.sending || self.composer.saving {
            return;
        }
        self.composer
            .attachments
            .retain(|attachment| attachment.staged_id != id);
        drop(self.service.blocking(move || {
            let _ = compose_attachment_release(id);
        }));
        self.compose_changed(window, cx);
    }

    pub(super) fn switch_draft_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .composer
            .next
            .as_ref()
            .is_some_and(|next| matches!(next, Next::Close))
            && !self.composer.dirty
        {
            self.proceed_switch(window, cx);
        } else {
            self.save_draft(window, cx);
        }
    }

    pub(super) fn compose_is_minimized(&self) -> bool {
        self.composer.mode == ComposeMode::Minimized
    }
}
