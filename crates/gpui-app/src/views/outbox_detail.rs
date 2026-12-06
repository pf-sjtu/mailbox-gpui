use super::{
    icons::IconName, operations::OutboxRow, outbox_actions::ACTIONS, overlays::Overlay,
    shell::Shell, ui,
};
use crate::{
    state::{MailScope, QuickFilter},
    theme::{FONT_SIZES, SPACING},
};
use gpui_kit::{
    Context, Div, FontWeight, InteractiveElement, ParentElement, StatefulInteractiveElement,
    Styled, div, prelude::FluentBuilder as _, px, rgb,
};

impl Shell {
    fn outbox_folder_label(&self, account: &str, id: Option<&str>) -> String {
        id.filter(|id| {
            self.state
                .folders
                .get(account)
                .is_some_and(|folders| folders.iter().any(|folder| folder.folder_id == *id))
        })
        .map_or_else(
            || self.i18n.text("outbox.folderUnavailable").to_owned(),
            |id| self.folder_label(id),
        )
    }

    pub(super) fn outbox_operation_label(&self, row: &OutboxRow) -> String {
        let key = match row.operation.as_deref() {
            Some("move") => "outbox.moveToFolder",
            Some("copy") => "outbox.copyToFolder",
            Some("set_flags") => "outbox.opFlags",
            Some("delete") => "outbox.opDelete",
            Some("append_draft") => "outbox.opDraft",
            _ if row.is_sync() => "outbox.syncGroup",
            _ => "outbox.opSend",
        };
        self.i18n.text(key).replace(
            "{folder}",
            &self.outbox_folder_label(&row.account, row.target.as_deref()),
        )
    }

    #[allow(clippy::too_many_lines, reason = "按阅读顺序呈现两种队列条目的详情")]
    pub(super) fn outbox_detail(&self, cx: &Context<Self>) -> Div {
        let theme = self.theme;
        let pane = div().flex_1().min_w_0().min_h_0().bg(rgb(theme.surface));
        let Some(row) = self
            .outbox
            .iter()
            .find(|row| Some(&row.id) == self.outbox_ui.selected.as_ref())
        else {
            return pane
                .flex()
                .flex_col()
                .justify_center()
                .child(ui::empty_state(
                    IconName::Send,
                    self.i18n.text("outbox.selectPrompt"),
                    "",
                    theme,
                ));
        };
        let name = row
            .subject
            .as_deref()
            .filter(|subject| !subject.trim().is_empty())
            .unwrap_or_else(|| self.i18n.text("mail.noSubject"))
            .to_owned();
        let operation = self.outbox_operation_label(row);
        let epoch = |timestamp: i64| {
            chrono::DateTime::from_timestamp(timestamp, 0)
                .map(|utc| {
                    let local = utc.with_timezone(&chrono::Local);
                    self.i18n.date_time(local.date_naive(), local.time())
                })
                .unwrap_or_default()
        };
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(SPACING[3]))
            .p(px(SPACING[5]))
            .child(
                div()
                    .whitespace_normal()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(FONT_SIZES[4]))
                    .child(name),
            )
            .child(outbox_meta(
                self.i18n.text("outbox.sortAccount"),
                row.account_label.clone(),
                theme,
            ))
            .child(outbox_meta(
                self.i18n.text("outbox.sortStatus"),
                self.i18n.text(row.status_label()).to_owned(),
                theme,
            ));
        if row.is_sync() {
            body = body
                .child(outbox_meta(
                    self.i18n.text("outbox.operation"),
                    operation,
                    theme,
                ))
                .child(outbox_meta(
                    self.i18n.text("outbox.sourceFolder"),
                    self.outbox_folder_label(&row.account, row.source.as_deref()),
                    theme,
                ))
                .child(outbox_meta(
                    self.i18n.text("outbox.targetFolder"),
                    self.outbox_folder_label(&row.account, row.target.as_deref()),
                    theme,
                ))
                .child(outbox_meta(
                    self.i18n.text("outbox.attempts"),
                    row.attempts.to_string(),
                    theme,
                ))
                .child(outbox_meta(
                    self.i18n.text("outbox.verificationHistory"),
                    if row.verification_history.is_empty() {
                        row.verified_at.map_or_else(
                            || self.i18n.text("outbox.noVerification").to_owned(),
                            |time| {
                                format!("{} · {}", epoch(time), self.i18n.text(row.status_label()))
                            },
                        )
                    } else {
                        row.verification_history
                            .iter()
                            .rev()
                            .map(|(time, code)| {
                                let reason = self.i18n.text(
                                    OutboxRow::reason_label(code).unwrap_or("outbox.statusVerify"),
                                );
                                format!("{} · {reason}", epoch(*time))
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    },
                    theme,
                ))
                .when_some(
                    row.local_mail.clone().zip(row.current_folder.clone()),
                    |body, (id, folder)| {
                        body.child(self.button(
                            "outbox-open-mail",
                            self.i18n.text("outbox.openMail"),
                            false,
                            move |this, w, cx| {
                                this.scope(
                                    MailScope::Folder(folder.clone()),
                                    "",
                                    QuickFilter::All,
                                    w,
                                    cx,
                                );
                                if this.query.scope != MailScope::Outbox {
                                    this.open_mail_by_id(id.clone(), w, cx);
                                }
                            },
                            cx,
                        ))
                    },
                );
        } else {
            body = body
                .child(outbox_meta(
                    self.i18n.text("outbox.recipients"),
                    if row.recipients.is_empty() {
                        self.i18n.text("outbox.unavailable").to_owned()
                    } else {
                        row.recipients.clone()
                    },
                    theme,
                ))
                .when(row.kind == "schedule", |body| {
                    body.child(outbox_meta(
                        self.i18n.text("outbox.scheduledAt"),
                        epoch(row.epoch),
                        theme,
                    ))
                })
                .child(outbox_meta(
                    self.i18n.text("outbox.preview"),
                    if row.body.is_empty() {
                        self.i18n.text("outbox.unavailable").to_owned()
                    } else {
                        row.body.clone()
                    },
                    theme,
                ))
                .child(self.outbox_send_actions(row, cx));
        }
        let action_buttons = div().flex().flex_wrap().gap(px(4.)).children(
            ACTIONS
                .into_iter()
                .filter(|(action, _)| self.writable() && row.can(*action))
                .map(|(action, label)| {
                    let target = (row.account.clone(), row.id.clone());
                    self.button(
                        label.spec().label(self.i18n),
                        label.spec().label(self.i18n),
                        false,
                        move |this, w, cx| {
                            this.request_outbox_action(vec![target.clone()], action, w, cx);
                        },
                        cx,
                    )
                }),
        );
        body = body
            .child(action_buttons)
            .when_some(row.reason_code(), |body, code| {
                body.child(div().flex().child(self.button(
                    "outbox-toggle-code",
                    self.i18n.text(if self.outbox_ui.show_code {
                        "outbox.hideCode"
                    } else {
                        "outbox.showCode"
                    }),
                    false,
                    |this, _, cx| {
                        this.outbox_ui.show_code = !this.outbox_ui.show_code;
                        cx.notify();
                    },
                    cx,
                )))
                .when(self.outbox_ui.show_code, |body| {
                    body.child(div().text_sm().whitespace_normal().child(code))
                })
            });
        pane.child(
            div()
                .id("outbox-detail")
                .w_full()
                .h_full()
                .overflow_y_scroll()
                .child(body),
        )
    }

    fn outbox_send_actions(&self, row: &OutboxRow, cx: &Context<Self>) -> Div {
        let account = row.account.clone();
        let id = row.id.clone();
        let scheduled = row.id.clone();
        let owner = row.account.clone();
        div()
            .flex()
            .flex_wrap()
            .gap(px(SPACING[2]))
            .when(self.writable() && row.scheduled(), |actions| {
                actions.child(self.button(
                    "outbox-cancel-send",
                    self.i18n.text("outbox.cancel"),
                    false,
                    move |this, w, cx| this.show_overlay(Overlay::CancelSend(id.clone()), w, cx),
                    cx,
                ))
            })
            .when_some(
                row.draft.clone().filter(|_| self.writable()),
                |actions, draft| {
                    actions.child(self.button(
                        "outbox-resume-draft",
                        self.i18n.text("outbox.resumeDraft"),
                        false,
                        move |this, w, cx| this.resume_draft(account.clone(), &draft, w, cx),
                        cx,
                    ))
                },
            )
            .when_some(
                row.local_mail
                    .clone()
                    .filter(|_| self.writable() && row.scheduled()),
                |actions, draft| {
                    actions.child(self.button(
                        "outbox-edit-scheduled",
                        self.i18n.text("outbox.editScheduled"),
                        false,
                        move |this, w, cx| {
                            let id = scheduled.clone();
                            let owner = owner.clone();
                            let draft = draft.clone();
                            this.join(
                                this.service.blocking(move || {
                                    mailbox_service::message::compose_cancel_scheduled(
                                        mailbox_service::dtos::ComposeCancelScheduledRequestDto {
                                            scheduled_send_id: id,
                                        },
                                    )
                                }),
                                w,
                                cx,
                                move |this, result, w, cx| {
                                    match result {
                                        Ok(_) => this.resume_draft(owner, &draft, w, cx),
                                        Err(error) => this.report(error, cx),
                                    }
                                    this.refresh_outbox(w, cx);
                                },
                            );
                        },
                        cx,
                    ))
                },
            )
    }
}

fn outbox_meta(label: &'static str, value: String, theme: crate::theme::MailboxTheme) -> Div {
    div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(3.))
        .child(div().text_sm().text_color(rgb(theme.muted)).child(label))
        .child(div().whitespace_normal().child(value))
}
