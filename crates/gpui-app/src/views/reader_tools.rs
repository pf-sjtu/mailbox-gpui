//! 附件、日历、联系人和原文服务。
use super::{overlays::Overlay, shell::Shell, tr};
use crate::html_view::safe_preview;
use gpui_kit::{Context, Window};
use mailbox_service::{
    calendar::{CalendarInvitePreviewRequest, calendar_invite_handle, calendar_invite_preview},
    dtos::{CalendarInviteHandleRequestDto, ContactAddSenderRequestDto, TaskFromMessageRequestDto},
    sync_commands::{
        attachment::{
            AttachmentRequest, message_attachment_bytes, message_attachment_cancel,
            message_attachment_prepare_open, message_attachment_save, message_attachment_save_as,
            remote::{RemoteAttachmentRequest, message_attachment_list},
            suggested_attachment_name,
        },
        source::{MessageSourceRequest, message_source},
    },
};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AttachmentSource {
    Metadata,
    Mime,
}

#[derive(Clone)]
pub(super) enum AttachmentState {
    Ready,
    Saving(String),
    Saved(String),
    Failed(String),
}

#[derive(Clone)]
pub(super) struct Attachment {
    pub name: String,
    pub bytes: u64,
    pub index: Option<usize>,
    pub remote: Option<String>,
    pub state: AttachmentState,
}

pub(super) struct Invite {
    ics: String,
    pub(super) title: String,
}

impl Attachment {
    fn request(&self, id: String, request_id: Option<String>) -> AttachmentRequest {
        AttachmentRequest {
            message_id: id,
            filename: self.name.clone(),
            attachment_index: self.index,
            remote_attachment_id: self.remote.clone(),
            request_id,
        }
    }
}

impl Shell {
    pub(super) fn open_attachment(&self, index: usize, window: &Window, cx: &Context<Self>) {
        let Some(request) = self.attachment_request(index) else {
            return;
        };
        let generation = self.reader_generation.current();
        self.task(
            message_attachment_prepare_open(request),
            window,
            cx,
            move |this, result, _, cx| {
                if this.locked || !this.reader_generation.accepts(generation) {
                    return;
                }
                match result {
                    Ok(file) => {
                        if !cfg!(feature = "ui-harness") {
                            cx.open_with_system(file.path());
                        }
                        this.opened_attachments.push(file);
                    }
                    Err(error) => this.report(error.to_string(), cx),
                }
            },
        );
    }

    pub(super) fn save_attachment_as(&self, index: usize, window: &Window, cx: &Context<Self>) {
        if cfg!(feature = "ui-harness") {
            return;
        }
        let Some(request) = self.attachment_request(index) else {
            return;
        };
        let generation = self.reader_generation.current();
        let filename = suggested_attachment_name(&request.filename);
        let home = std::env::home_dir().unwrap_or_else(std::env::temp_dir);
        let downloads = home.join("Downloads");
        let directory = if downloads.is_dir() {
            &downloads
        } else {
            &home
        };
        let pick = cx.prompt_for_new_path(directory, Some(&filename));
        self.task(
            async move {
                pick.await
                    .map_err(|error| error.to_string())?
                    .map_err(|error| error.to_string())
            },
            window,
            cx,
            move |this, result, window, cx| {
                if this.locked || !this.reader_generation.accepts(generation) {
                    return;
                }
                match result {
                    Ok(Some(path)) => this.task(
                        message_attachment_save_as(request, path),
                        window,
                        cx,
                        |this, saved, _, cx| {
                            this.report(
                                saved.map_or_else(|error| error.to_string(), |result| result.path),
                                cx,
                            );
                        },
                    ),
                    Ok(None) => {}
                    Err(error) => this.report(error, cx),
                }
            },
        );
    }

    fn attachment_request(&self, index: usize) -> Option<AttachmentRequest> {
        let reading = self.reading.as_ref().filter(|_| !self.locked)?;
        Some(
            reading
                .attachments
                .get(index)?
                .request(reading.mail.id.clone(), None),
        )
    }

    pub(super) fn load_reader_details(
        &self,
        id: String,
        generation: u64,
        window: &Window,
        cx: &Context<Self>,
    ) {
        if self.reading.as_ref().is_none_or(|r| !r.mail.has_attachment) {
            return;
        }
        let account = self
            .reading
            .as_ref()
            .and_then(|r| r.mail.account_id.parse::<Uuid>().ok());
        let target = id.clone();
        self.task(
            async move {
                message_attachment_list(RemoteAttachmentRequest { message_id: target })
                    .await
                    .ok()
                    .map(|response| {
                        response
                            .attachments
                            .into_iter()
                            .map(|a| Attachment {
                                name: a.filename,
                                bytes: u64::from(a.encoded_size),
                                index: None,
                                remote: Some(a.remote_attachment_id.to_string()),
                                state: AttachmentState::Ready,
                            })
                            .collect::<Vec<_>>()
                    })
            },
            window,
            cx,
            move |this, rows, window, cx| {
                if !this.reader_generation.accepts(generation) {
                    return;
                }
                let Some(reading) = this.reading.as_mut() else {
                    return;
                };
                if reading.attachment_source == AttachmentSource::Metadata
                    && let Some(rows) = rows.filter(|rows| !rows.is_empty())
                {
                    reading.attachments = rows;
                }
                this.load_invite(id, account, generation, window, cx);
                cx.notify();
            },
        );
    }

    pub(super) fn load_invite(
        &mut self,
        id: String,
        account: Option<Uuid>,
        generation: u64,
        window: &Window,
        cx: &Context<Self>,
    ) {
        let Some(account_id) = account else {
            return;
        };
        let Some(reading) = self.reading.as_mut() else {
            return;
        };
        if reading.invite_requested {
            return;
        }
        let Some(attachment) = reading.attachments.iter().find(|a| {
            a.name.to_ascii_lowercase().ends_with(".ics")
                && a.bytes <= 128 * 1024
                && a.index.is_some()
        }) else {
            return;
        };
        let request = attachment.request(id, None);
        reading.invite_requested = true;
        self.task(
            async move {
                let data = message_attachment_bytes(request).await.ok()?;
                let ics = String::from_utf8(data.bytes).ok()?;
                let input = ics.clone();
                let event = tokio::task::spawn_blocking(move || {
                    calendar_invite_preview(CalendarInvitePreviewRequest {
                        account_id,
                        ics: input,
                    })
                })
                .await
                .ok()?
                .ok()?;
                Some(Invite {
                    ics,
                    title: event.title,
                })
            },
            window,
            cx,
            move |this, invite, _, cx| {
                if this.reader_generation.accepts(generation)
                    && let Some(reading) = this.reading.as_mut()
                {
                    reading.invite = invite;
                    cx.notify();
                }
            },
        );
    }

    pub(super) fn save_attachment(
        &mut self,
        index: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(reading) = self.reading.as_mut() else {
            return;
        };
        let Some(attachment) = reading.attachments.get_mut(index) else {
            return;
        };
        match attachment.state.clone() {
            AttachmentState::Saving(id) => {
                drop(self.service.blocking(move || {
                    let _ = message_attachment_cancel(id);
                }));
                return;
            }
            AttachmentState::Saved(path) => {
                self.report(path, cx);
                return;
            }
            AttachmentState::Failed(error) => {
                let _ = error;
            }
            AttachmentState::Ready => {}
        }
        let id = Uuid::new_v4().to_string();
        let request = attachment.request(reading.mail.id.clone(), Some(id.clone()));
        attachment.state = AttachmentState::Saving(id.clone());
        let generation = self.reader_generation.current();
        self.task(
            message_attachment_save(request),
            window,
            cx,
            move |this, result, _, cx| {
                if !this.reader_generation.accepts(generation) {
                    return;
                }
                if let Some(attachment) = this
                    .reading
                    .as_mut()
                    .and_then(|reading| reading.attachments.get_mut(index))
                    && matches!(&attachment.state, AttachmentState::Saving(active) if active == &id)
                {
                    attachment.state = match result {
                        Ok(saved) => {
                            // UI 采集构建不弹出资源管理器。
                            if !cfg!(feature = "ui-harness") {
                                mailbox_service::sync_commands::attachment::reveal_in_file_manager(
                                    std::path::Path::new(&saved.path),
                                );
                            }
                            AttachmentState::Saved(saved.path)
                        }
                        Err(error) => AttachmentState::Failed(error.to_string()),
                    };
                    let failure = if let AttachmentState::Failed(error) = &attachment.state {
                        Some(error.clone())
                    } else {
                        None
                    };
                    if let Some(error) = failure {
                        this.report(error, cx);
                    }
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    pub(super) fn reader_source(&self, export: bool, window: &Window, cx: &Context<Self>) {
        let Some(message_id) = self
            .reading
            .as_ref()
            .and_then(|reading| reading.mail.id.parse::<Uuid>().ok())
        else {
            return;
        };
        let generation = self.reader_generation.current();
        let export_filename = export.then(|| format!("Mailbox-{message_id}.eml"));
        self.task(
            message_source(MessageSourceRequest {
                message_id,
                export_filename,
            }),
            window,
            cx,
            move |this, result, window, cx| {
                if !this.reader_generation.accepts(generation) {
                    return;
                }
                match result {
                    Ok(source) => {
                        if let Some(headers) = source.headers.filter(|_| !export) {
                            this.show_overlay(Overlay::Text(headers), window, cx);
                        } else {
                            this.report(
                                source.export_path.unwrap_or_else(|| {
                                    format!(
                                        "{} · {}",
                                        tr(this.i18n, "原文不可用", "Original source unavailable"),
                                        source.status
                                    )
                                }),
                                cx,
                            );
                        }
                    }
                    Err(error) => this.report(error, cx),
                }
            },
        );
    }

    pub(super) fn preview_in_browser(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(reading) = &self.reading else {
            return;
        };
        let Some(raw) = reading.html.clone() else {
            return;
        };
        if let Err(error) = mailbox_service::network_policy::require_network_access() {
            self.report(error.to_string(), cx);
            return;
        }
        let title = reading.mail.subject.clone();
        let private = self.preview_epoch.clone();
        let epoch = private.load(std::sync::atomic::Ordering::Acquire);
        let generation = self.reader_generation.current();
        self.join(
            self.service.blocking(move || {
                safe_preview::export_safe_browser_preview_if(&raw, &title, || {
                    private.load(std::sync::atomic::Ordering::Acquire) == epoch
                })
            }),
            window,
            cx,
            move |this, result, _, cx| match result {
                Ok(path) if this.reader_generation.accepts(generation) => {
                    if let Ok(url) = url::Url::from_file_path(path) {
                        cx.open_url(url.as_str());
                    }
                }
                Ok(_) => {}
                Err(error) => this.report(error, cx),
            },
        );
    }

    pub(super) fn sender_action(&self, task: bool, window: &Window, cx: &Context<Self>) {
        let Some(reading) = &self.reading else {
            return;
        };
        let message_id = reading.mail.id.clone();
        self.join(
            self.service.blocking(move || {
                if task {
                    mailbox_service::task::task_from_message(TaskFromMessageRequestDto {
                        message_id,
                        due_at_epoch_secs: None,
                        priority: "normal".to_owned(),
                    })
                    .map(|_| ())
                } else {
                    mailbox_service::contacts::contact_add_sender_from_message(
                        ContactAddSenderRequestDto { message_id },
                    )
                    .map(|_| ())
                }
            }),
            window,
            cx,
            move |this, result, _, cx| {
                let success = if task {
                    tr(this.i18n, "已创建待办", "Task created")
                } else {
                    tr(this.i18n, "已保存发件人", "Sender saved")
                };
                this.report(result.err().unwrap_or_else(|| success.to_owned()), cx);
            },
        );
    }

    pub(super) fn toggle_vip(&self, window: &Window, cx: &Context<Self>) {
        let Some(reading) = &self.reading else {
            return;
        };
        let message_id = reading.mail.id.clone();
        let generation = self.reader_generation.current();
        self.join(
            self.service.blocking(move || {
                let contact = mailbox_service::contacts::contact_add_sender_from_message(
                    ContactAddSenderRequestDto { message_id },
                )?;
                mailbox_service::contacts::contact_upsert(
                    mailbox_service::dtos::ContactUpsertRequestDto {
                        account_id: contact.account_id,
                        contact_id: Some(contact.contact_id),
                        display_name: contact.display_name,
                        family_name: contact.family_name,
                        given_name: contact.given_name,
                        sort_key: Some(contact.sort_key),
                        source: Some(contact.source),
                        organization: contact.organization,
                        title: contact.title,
                        notes: contact.notes,
                        vip: Some(!contact.vip),
                        emails: contact.emails,
                        phones: contact.phones,
                    },
                )
                .map(|row| row.vip)
            }),
            window,
            cx,
            move |this, result, window, cx| match result {
                Ok(vip) => {
                    if this.reader_generation.accepts(generation)
                        && let Some(reading) = this.reading.as_mut()
                    {
                        reading.mail.vip = vip;
                    }
                    this.report(
                        if vip {
                            tr(this.i18n, "已设为 VIP", "Marked VIP")
                        } else {
                            tr(this.i18n, "已取消 VIP", "VIP removed")
                        }
                        .to_owned(),
                        cx,
                    );
                    this.refresh_navigation(window, cx);
                }
                Err(error) => this.report(error, cx),
            },
        );
    }
    pub(super) fn respond_invite(&self, response: &str, window: &Window, cx: &Context<Self>) {
        let Some(reading) = &self.reading else {
            return;
        };
        let Some(invite) = &reading.invite else {
            return;
        };
        let request = CalendarInviteHandleRequestDto {
            account_id: reading.mail.account_id.clone(),
            ics: invite.ics.clone(),
            response: response.to_owned(),
        };
        self.join(
            self.service
                .blocking(move || calendar_invite_handle(request)),
            window,
            cx,
            |this, result, _, cx| {
                let feedback = match result {
                    Ok(item) if item.rsvp_reply_required => tr(
                        this.i18n,
                        "已记入日历，邀请要求回复组织者",
                        "Saved to calendar · Organizer requests a reply",
                    )
                    .to_owned(),
                    Ok(_) => tr(this.i18n, "已记入日历", "Saved to calendar").to_owned(),
                    Err(error) => error,
                };
                this.report(feedback, cx);
            },
        );
    }
}
