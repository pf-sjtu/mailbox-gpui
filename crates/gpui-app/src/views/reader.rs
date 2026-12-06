//! 原生阅读器。信封立即可见，正文按请求代次升级。
use super::{Pane, WorkspaceRoute, reader_tools::AttachmentSource, shell::Shell};
use crate::html_view::{SafeDocument, parse_html, parse_plain_text, render::ReaderState};
use gpui_kit::{Context, Window};
use mailbox_service::{
    crypto::mail_security_scan,
    dtos::{
        AiMessageSummaryRequestDto, MailSecurityScanDto, MailSecurityScanRequestDto,
        MessageEnvelopeDto,
    },
    sync_commands::{
        CharsetRepairFailure, MessageBodyDto, MessageBodyRequestDto, ReaderBodyResult,
        ReplyHeadersDto, message_cancel_body, message_get_body, message_get_body_preview,
        message_open_reader_with_progress,
    },
};
use uuid::Uuid;

#[derive(Clone, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "沿用服务端信封互相独立的标记"
)]
pub(super) struct MailSelection {
    pub id: String,
    pub account_id: String,
    pub folder_id: String,
    pub subject: String,
    pub sender: String,
    pub from_address: String,
    pub snippet: String,
    pub date: Option<i64>,
    pub seen: bool,
    pub starred: bool,
    pub snoozed: Option<i64>,
    pub vip: bool,
    pub has_attachment: bool,
}

impl From<&MessageEnvelopeDto> for MailSelection {
    fn from(row: &MessageEnvelopeDto) -> Self {
        Self {
            id: row.message_id.clone(),
            account_id: row.account_id.clone(),
            folder_id: row.folder_id.clone(),
            subject: row.subject.clone(),
            sender: row
                .from_display_name
                .clone()
                .unwrap_or_else(|| row.from_address.clone()),
            from_address: row.from_address.clone(),
            snippet: row.snippet.clone(),
            date: row.date_epoch,
            seen: row.seen,
            starred: row.flagged,
            snoozed: row.snoozed_until_epoch,
            vip: row.is_vip,
            has_attachment: row.has_attachment,
        }
    }
}

pub(super) struct Reading {
    pub mail: MailSelection,
    pub request: Option<Uuid>,
    pub doc: SafeDocument,
    pub html: Option<String>,
    pub plain: String,
    pub headers: Option<ReplyHeadersDto>,
    pub security: Option<MailSecurityScanDto>,
    pub summary: Option<mailbox_service::dtos::MessageAiSummaryDto>,
    pub ai_job: Option<String>,
    pub manual_summary: Option<String>,
    pub attachments: Vec<super::reader_tools::Attachment>,
    pub attachment_source: AttachmentSource,
    pub invite: Option<super::reader_tools::Invite>,
    pub invite_requested: bool,
    pub view: ReaderState,
    pub controls: ReaderControls,
    pub remote_images: std::collections::HashMap<url::Url, std::sync::Arc<gpui_kit::Image>>,
    pub loading_remote: bool,
    pub details_open: bool,
    pub error: Option<String>,
    pub charset_repair: Option<CharsetRepairStatus>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CharsetRepairStatus {
    Repairing,
    Deferred(CharsetRepairFailure),
}

impl CharsetRepairStatus {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Repairing => "native.reader.charsetRepairing",
            Self::Deferred(CharsetRepairFailure::Offline) => "native.reader.charsetOffline",
            Self::Deferred(CharsetRepairFailure::ReadOnly) => "native.reader.charsetReadOnly",
            Self::Deferred(CharsetRepairFailure::AccountUnavailable) => {
                "native.reader.charsetAccountUnavailable"
            }
            Self::Deferred(CharsetRepairFailure::RetryLater) => "native.reader.charsetRetryLater",
            Self::Deferred(CharsetRepairFailure::Failed) => "native.reader.charsetFailed",
        }
    }
}

#[derive(Default)]
pub(super) struct ReaderControls {
    pub original_light: bool,
    pub find_open: bool,
    pub summary_open: bool,
}

impl Reading {
    pub(super) fn release_images(&self, cx: &mut gpui_kit::App) {
        self.view.release_images(cx);
        for image in self.remote_images.values() {
            image.clone().remove_asset(cx);
        }
    }

    fn apply_full_body(&mut self, body: FullBody) {
        self.doc = body.document;
        self.html = body.html;
        self.plain = body.plain;
        self.headers = body.headers;
        self.security = body.security;
        if self
            .attachments
            .iter()
            .all(|a| matches!(a.state, super::reader_tools::AttachmentState::Ready))
            && body.has_mime_attachments
        {
            self.attachments = body.attachments;
            self.attachment_source = AttachmentSource::Mime;
        }
    }
}

struct FullBody {
    document: SafeDocument,
    html: Option<String>,
    plain: String,
    headers: Option<ReplyHeadersDto>,
    security: Option<MailSecurityScanDto>,
    attachments: Vec<super::reader_tools::Attachment>,
    has_mime_attachments: bool,
    charset_repair_failure: Option<CharsetRepairFailure>,
}

impl From<MessageBodyDto> for FullBody {
    fn from(body: MessageBodyDto) -> Self {
        let (document, security) = body.html.as_ref().map_or_else(
            || (parse_plain_text(&body.text), None),
            |html| {
                (
                    if body.html_synthesized {
                        parse_plain_text(&body.text)
                    } else {
                        parse_html(html)
                    },
                    Some(mail_security_scan(MailSecurityScanRequestDto {
                        html: html.clone(),
                    })),
                )
            },
        );
        let has_mime_attachments = !body.attachments.is_empty();
        let inline_images = document.inline_image_keys();
        let attachments = body
            .attachments
            .into_iter()
            .filter(|a| !a.is_inline || a.mime_type.starts_with("image/"))
            .filter(|attachment| {
                attachment
                    .inline_image_key
                    .is_none_or(|key| !inline_images.contains(&key))
            })
            .map(|a| super::reader_tools::Attachment {
                name: a.filename,
                bytes: a.size,
                index: Some(a.attachment_index),
                remote: None,
                state: super::reader_tools::AttachmentState::Ready,
            })
            .collect();
        Self {
            document,
            html: body.html,
            plain: body.text,
            headers: body.reply_headers,
            security,
            attachments,
            has_mime_attachments,
            charset_repair_failure: body.charset_repair_failure,
        }
    }
}

enum ReadUpdate {
    Preview(String),
    Full(Box<FullBody>),
    Repairing(Option<Box<FullBody>>),
    Error(String),
}

impl Shell {
    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_reader_matches(&self) -> (usize, usize) {
        self.reading
            .as_ref()
            .map_or((0, 0), |reading| reading.view.match_status())
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_loaded_mail(&self, id: Uuid) -> bool {
        self.reading
            .as_ref()
            .is_some_and(|reading| reading.mail.id == id.to_string() && !reading.plain.is_empty())
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_show_charset_repair(&mut self, id: Uuid) -> bool {
        let Some(reading) = self.reading.as_mut().filter(|reading| {
            reading.mail.id == id.to_string()
                && reading.request.is_none()
                && reading.plain.contains('\u{fffd}')
        }) else {
            return false;
        };
        reading.charset_repair = Some(CharsetRepairStatus::Repairing);
        true
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_charset_mail_ready(&self, id: Uuid) -> bool {
        self.harness_charset_mail_checks(id)
            .into_iter()
            .all(std::convert::identity)
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_charset_mail_checks(&self, id: Uuid) -> [bool; 5] {
        self.reading.as_ref().map_or([false; 5], |reading| {
            [
                reading.mail.id == id.to_string(),
                reading.plain.contains("中文页脚") && !reading.plain.contains('\u{fffd}'),
                reading.doc.inline_image_keys().len() == 1,
                reading.attachments.len() == 1 && reading.attachments[0].name == "survey-guide.pdf",
                self.state.messages.iter().any(|row| {
                    row.message_id == reading.mail.id
                        && row.snippet.starts_with("员工满意度调查邀请")
                }),
            ]
        })
    }

    #[allow(clippy::too_many_lines, reason = "同一视图的层级与交互按阅读顺序声明")]
    pub(super) fn select_mail(
        &mut self,
        mail: MailSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.locked {
            return;
        }
        self.route = WorkspaceRoute::Mail;
        self.layout.narrow = Pane::Reader;
        if self.layout.collapsed(Pane::Reader) {
            self.toggle_pane(Pane::Reader, window, cx);
        }
        if self
            .reading
            .as_ref()
            .is_some_and(|reading| reading.mail.id == mail.id)
        {
            cx.notify();
            return;
        }
        self.remote_epoch
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        self.pending_row_reply = None;
        gpui_kit::base::TextSelection::clear(window, cx);
        let request = self.reading.take().and_then(|old| {
            old.release_images(cx);
            old.request
        });
        if let Some(request) = request {
            drop(self.service.blocking(move || {
                let _ = message_cancel_body(request);
            }));
        }
        let generation = self.reader_generation.advance();
        let request = Uuid::new_v4();
        let id = mail.id.clone();
        self.find
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.reading = Some(Reading {
            doc: parse_plain_text(&mail.snippet),
            mail,
            request: Some(request),
            html: None,
            plain: String::new(),
            headers: None,
            security: None,
            summary: None,
            ai_job: None,
            manual_summary: None,
            attachments: Vec::new(),
            attachment_source: AttachmentSource::Metadata,
            invite: None,
            invite_requested: false,
            view: ReaderState::default(),
            controls: ReaderControls::default(),
            details_open: false,
            remote_images: std::collections::HashMap::new(),
            loading_remote: false,
            error: None,
            charset_repair: None,
        });
        self.focus.focus(window, cx);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let task_id = id.clone();
        let job = self.service.run(async move {
            load_reading(task_id, request, tx).await;
        });
        cx.spawn_in(window, async move |weak, cx| {
            while let Some(result) = rx.recv().await {
                if !weak
                    .update_in(cx, |this, window, cx| {
                        if this.locked || !this.reader_generation.accepts(generation) {
                            return false;
                        }
                        let repairing = matches!(&result, ReadUpdate::Repairing(_));
                        let refresh_preview = matches!(&result, ReadUpdate::Full(body) if body.charset_repair_failure.is_none())
                            && this.reading.as_ref().is_some_and(|reading| {
                                let snippet = reading.mail.snippet.trim();
                                reading.charset_repair == Some(CharsetRepairStatus::Repairing)
                                    || snippet.is_empty()
                                    || snippet == reading.mail.subject.trim()
                                    || mailbox_core::preview::damaged_preview(snippet)
                            });
                        if let Some(reading) = this.reading.as_mut() {
                            match result {
                                ReadUpdate::Preview(text) if !text.is_empty() => {
                                    reading.doc = parse_plain_text(&text);
                                    reading.plain = text;
                                }
                                ReadUpdate::Preview(_) => {}
                                ReadUpdate::Full(body) => {
                                    reading.charset_repair = body.charset_repair_failure.map(CharsetRepairStatus::Deferred);
                                    reading.apply_full_body(*body);
                                }
                                ReadUpdate::Repairing(cached) => {
                                    if let Some(body) = cached {
                                        reading.apply_full_body(*body);
                                    }
                                    reading.charset_repair = Some(CharsetRepairStatus::Repairing);
                                }
                                ReadUpdate::Error(error) => {
                                    reading.charset_repair = None;
                                    reading.error = Some(error);
                                }
                            }
                        }
                        let info = this
                            .reading
                            .as_ref()
                            .map(|r| (r.mail.id.clone(), r.mail.account_id.parse().ok()));
                        if !repairing && let Some((id, account)) = info {
                            this.load_invite(id, account, generation, window, cx);
                            this.load_trusted_images(window, cx);
                        }
                        if refresh_preview {
                            this.refresh_data(super::shell_data::Refresh::Merge, window, cx);
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
            job.abort();
            let _ = weak.update_in(cx, |this, window, cx| {
                if this.reader_generation.accepts(generation)
                    && let Some(reading) = this.reading.as_mut()
                {
                    reading.request = None;
                    if let Some((id, command)) = this.pending_row_reply.take()
                        && id == reading.mail.id
                    {
                        this.new_mail(command, window, cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        let ai_id = id.clone();
        self.task(
            mailbox_service::ai::triage::commands::ai_message_summary_get(
                AiMessageSummaryRequestDto { message_id: ai_id },
            ),
            window,
            cx,
            move |this, summary, _, cx| {
                if this.reader_generation.accepts(generation)
                    && let Some(reading) = this.reading.as_mut()
                    && reading.summary.is_none()
                {
                    reading.summary = summary.ok().flatten();
                    cx.notify();
                }
            },
        );
        self.load_reader_details(id, generation, window, cx);
        cx.notify();
    }
}

async fn load_reading(
    id: String,
    request_id: Uuid,
    tx: tokio::sync::mpsc::UnboundedSender<ReadUpdate>,
) {
    let request = || MessageBodyRequestDto {
        message_id: id.clone(),
        request_id: Some(request_id),
    };
    if let Ok(id) = id.parse()
        && let Ok(Some(preview)) = message_get_body_preview(id).await
        && tx.send(ReadUpdate::Preview(preview.text)).is_err()
    {
        return;
    }
    let progress = tx.clone();
    match message_open_reader_with_progress(request(), move |cached| {
        let _ = progress.send(ReadUpdate::Repairing(
            cached.map(|body| Box::new(body.into())),
        ));
    })
    .await
    {
        Ok(
            ReaderBodyResult::Body { body }
            | ReaderBodyResult::Archive {
                body: Some(body), ..
            },
        ) => {
            let _ = tx.send(ReadUpdate::Full(Box::new(body.into())));
            return;
        }
        Ok(
            ReaderBodyResult::Preview { preview }
            | ReaderBodyResult::Archive {
                preview: Some(preview),
                ..
            },
        ) => {
            let _ = tx.send(ReadUpdate::Preview(preview.text));
        }
        Ok(ReaderBodyResult::Archive { .. }) | Err(_) => {}
    }
    let update = match message_get_body(request()).await {
        Ok(body) => ReadUpdate::Full(Box::new(body.into())),
        Err(error) => ReadUpdate::Error(error),
    };
    let _ = tx.send(update);
}

#[cfg(test)]
mod inline_attachment_tests {
    use super::*;
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use mailbox_service::sync_commands::MailAttachmentDto;

    #[test]
    fn only_renderable_referenced_inline_images_are_removed_from_chips() {
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/Z9sAAAAASUVORK5CYII=";
        let image_key = MailAttachmentDto::image_key(&STANDARD.decode(png).unwrap());
        let attachment = |index, inline: bool, key| MailAttachmentDto {
            attachment_index: index,
            filename: "poster.png".into(),
            mime_type: "image/png".into(),
            size: 68,
            is_inline: inline,
            content_id: inline.then(|| format!("image-{index}@fixture")),
            inline_image_key: key,
            content_base64: String::new(),
        };
        let full = FullBody::from(MessageBodyDto {
            message_id: String::new(),
            text: "中文页脚".into(),
            html: Some(format!(
                "<div><img style='float:left;position:absolute' src='data:image/png;base64,{png}'><p>中文页脚</p></div>"
            )),
            html_synthesized: false,
            downloaded: false,
            charset_repair_failure: None,
            attachments: vec![
                attachment(0, true, Some(image_key)),
                attachment(1, true, Some(image_key.wrapping_add(1))),
                attachment(2, false, None),
            ],
            reply_headers: None,
        });
        assert!(full.has_mime_attachments);
        assert_eq!(
            full.attachments
                .iter()
                .map(|a| a.index.unwrap())
                .collect::<Vec<_>>(),
            [1, 2]
        );
        assert!(matches!(
            full.document.blocks(),
            [
                crate::html_view::Block::Image { .. },
                crate::html_view::Block::Paragraph(_)
            ]
        ));
    }
}
