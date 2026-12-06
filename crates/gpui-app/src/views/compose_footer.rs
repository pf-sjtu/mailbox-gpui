//! 发信控制、附件列表和 AI 草稿预览。
use super::{
    compose_actions::SendMode,
    icons::{IconName, icon},
    overlays::Overlay,
    shell::{Shell, panel_head},
    tr, ui,
};
use crate::{
    actions::catalog::Group,
    theme::SPACING,
    views::ui::context_menu::{Menu, MenuItem, dropdown},
};
use gpui_kit::{
    Context, Div, IntoElement, ParentElement, Styled, Window,
    component::{
        Disableable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use mailbox_service::{
    ai::{ai_cancel, ai_draft_reply},
    dtos::{AiDraftReplyRequestDto, AiJobRequestDto},
};

impl Shell {
    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_b7_compose(
        &mut self,
        sender_fields: bool,
        recipient: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composer.show_sender_fields = sender_fields;
        if recipient {
            self.composer.to.update(cx, |input, cx| {
                input.set_value("review@example.test", w, cx);
            });
        }
        cx.notify();
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_b7_scroll_picker(&self, bounds: gpui_kit::Bounds<gpui_kit::Pixels>) {
        let scroll = &self.composer.fields_scroll;
        let viewport = scroll.bounds();
        let delta = (bounds.bottom() - viewport.bottom() + px(6.)).max(px(0.));
        let offset = scroll.offset();
        scroll.set_offset(gpui_kit::point(
            offset.x,
            (offset.y - delta).max(-scroll.max_offset().y),
        ));
    }

    pub(super) fn compose_attachments(&self, cx: &Context<Self>) -> Div {
        let c = &self.composer;
        div()
            .flex()
            .flex_wrap()
            .gap(px(SPACING[1]))
            .child(Self::on_control(
                ui::secondary_labeled_icon(
                    "pick-attachments",
                    self.i18n.text(if c.pick.is_some() {
                        "compose.attachmentCancel"
                    } else {
                        "compose.addAttachment"
                    }),
                    if c.pick.is_some() {
                        IconName::X
                    } else {
                        IconName::Paperclip
                    },
                    self.theme,
                ),
                |this, w, cx| this.select_attachments(w, cx),
                cx,
            ))
            .when_some(c.pick_status.as_ref(), |row, status| {
                row.child(status.clone())
            })
            .children(c.attachments.iter().map(|a| {
                let id = a.staged_id;
                let t = self.theme;
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .min_w_0()
                    .max_w_full()
                    .h(px(30.))
                    .pl(px(8.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgb(t.border_soft))
                    .bg(rgb(t.secondary))
                    .child(icon(IconName::FileText, 14., t.muted))
                    .child(div().min_w_0().truncate().child(a.filename.clone()))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(11.))
                            .text_color(rgb(t.muted))
                            .child(self.i18n.bytes(a.size as u64)),
                    )
                    .child(
                        self.icon_button(
                            id.to_string(),
                            self.i18n.text("native.ui.removeAttachment"),
                            IconName::X,
                            move |this, w, cx| this.remove_attachment(id, w, cx),
                            cx,
                        )
                        .size(px(24.)),
                    )
            }))
    }

    pub(super) fn compose_ai_preview(&self, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .when_some(self.composer.ai_preview.as_ref(), |row, preview| {
                let value = preview.clone();
                row.child(preview.clone()).child(self.button(
                    "apply-ai-draft",
                    tr(self.i18n, "应用 AI 草稿", "Apply AI draft"),
                    false,
                    move |this, w, cx| {
                        if this.composer.saving || this.composer.sending {
                            return;
                        }
                        this.composer
                            .body
                            .update(cx, |i, cx| i.set_value(value.clone(), w, cx));
                        this.composer.ai_preview = None;
                        this.compose_changed(w, cx);
                    },
                    cx,
                ))
            })
    }

    pub(super) fn compose_footer(&self, short: bool, cx: &Context<Self>) -> Div {
        let busy = self.composer.saving || self.composer.sending || self.composer.pick.is_some();
        let can_send =
            self.writable() && self.composer.account.is_some() && self.composer.has_recipient(cx);
        let i18n = self.i18n;
        let session = self.composer.session;
        let title = i18n.text("native.ui.sendOptions");
        let items = [
            ("native.ui.sendUndo", IconName::Timer, false),
            ("native.ui.sendAt", IconName::CalendarClock, true),
        ]
        .into_iter()
        .map(|(key, icon, schedule)| {
            MenuItem::new(i18n.text(key), move |this, w, cx| {
                if this.composer.session != session
                    || !this.writable()
                    || !this.composer.has_recipient(cx)
                {
                    return;
                }
                if schedule {
                    this.show_overlay(Overlay::Schedule, w, cx);
                } else {
                    this.send_draft(SendMode::Undo, w, cx);
                }
            })
            .icon(icon)
        })
        .collect();
        let options = dropdown(
            "send-options-anchor",
            ui::secondary_icon("send-options", title, IconName::ChevronDown, self.theme),
            Menu {
                title: title.into(),
                items,
            },
            cx.weak_entity(),
        )
        .disabled(!can_send);
        let ai = self
            .state
            .config
            .as_ref()
            .is_some_and(|config| config.ai_enabled);
        panel_head(self.theme)
            .gap(px(SPACING[1]))
            .flex_wrap()
            .when(busy, |row| row.child(tr(self.i18n, "处理中", "Working")))
            .when(!busy, |row| {
                let send = Button::new("send-now")
                    .primary()
                    .label(i18n.text("compose.send"))
                    .disabled(!can_send)
                    .h(px(30.))
                    .on_click(cx.listener(|this, _, w, cx| this.send_draft(SendMode::Now, w, cx)));
                row.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(2.))
                        .child(send)
                        .child(options),
                )
                .child(self.button(
                    "save-draft",
                    tr(self.i18n, "保存草稿", "Save draft"),
                    false,
                    |this, w, cx| this.save_draft(w, cx),
                    cx,
                ))
                .when(short, |row| row.child(self.compact_attachments(cx)))
                .when(ai, |row| {
                    row.child(self.button(
                        "ai-draft",
                        if self.composer.ai_job.is_some() {
                            tr(self.i18n, "取消 AI 草稿", "Cancel AI draft")
                        } else {
                            tr(self.i18n, "AI 辅助", "AI assistance")
                        },
                        false,
                        super::shell::Shell::ai_compose_button,
                        cx,
                    ))
                })
            })
    }

    fn compact_attachments(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let session = self.composer.session;
        let i18n = self.i18n;
        let files = self
            .composer
            .attachments
            .iter()
            .map(|file| (file.staged_id, file.filename.clone()))
            .collect::<Vec<_>>();
        let label = i18n
            .text("native.ui.attachmentTotal")
            .replace("{count}", &files.len().to_string());
        let mut items = vec![
            MenuItem::new(i18n.text("compose.addAttachment"), move |this, w, cx| {
                if this.composer.session == session {
                    this.select_attachments(w, cx);
                }
            })
            .icon(IconName::Paperclip)
            .in_group(Group::Frequent),
        ];
        let remove = i18n.text("native.ui.removeAttachment");
        items.extend(files.into_iter().map(|(id, filename)| {
            MenuItem::new(remove, move |this, w, cx| {
                if this.composer.session == session {
                    this.remove_attachment(id, w, cx);
                }
            })
            .captioned(format!("{remove} · {filename}"))
            .icon(IconName::X)
            .in_group(Group::Manage)
        }));
        dropdown(
            "compact-attachments-anchor",
            ui::secondary_labeled_icon(
                "compact-attachments",
                label.clone(),
                IconName::Paperclip,
                self.theme,
            ),
            Menu {
                title: label,
                items,
            },
            cx.weak_entity(),
        )
    }

    fn ai_compose_button(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(job_id) = self.composer.ai_job.clone() {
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
        } else {
            self.show_overlay(Overlay::AiDraft, window, cx);
        }
    }

    pub(super) fn request_ai_draft(&self, prompt: String, window: &Window, cx: &Context<Self>) {
        if !self.writable() || prompt.trim().is_empty() {
            return;
        }
        let session = self.composer.session;
        let message_id = self.composer.origin.clone();
        self.join(
            self.service.blocking(move || {
                ai_draft_reply(AiDraftReplyRequestDto {
                    message_id,
                    prompt,
                    tone: None,
                })
            }),
            window,
            cx,
            move |this, result, window, cx| {
                if this.composer.session != session {
                    return;
                }
                match result {
                    Ok(job) => {
                        this.composer.ai_job = Some(job.job_id.clone());
                        if let Ok(id) = job.job_id.parse() {
                            this.ai_job_changed(id, window, cx);
                        }
                    }
                    Err(error) => this.report(error, cx),
                }
                cx.notify();
            },
        );
    }
}
