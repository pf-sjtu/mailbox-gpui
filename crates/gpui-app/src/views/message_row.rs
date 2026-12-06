//! 邮件行、速操作与独立批选。
use super::{
    icons::{IconName, icon},
    operations::Operation,
    reader::MailSelection,
    shell::Shell,
    tr, ui,
};
use crate::{
    actions,
    theme::{FONT_SIZES, ListDensity, SPACING},
};
use gpui_kit::{
    ClickEvent, Context, Div, FocusHandle, FontWeight, InteractiveElement, KeyboardButton,
    ParentElement, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _,
    px, rgb,
};
use mailbox_service::dtos::MessageEnvelopeDto;

fn message_preview(snippet: &str, subject: &str, metadata: impl FnOnce() -> String) -> String {
    let snippet = snippet.split_whitespace().collect::<Vec<_>>().join(" ");
    if snippet.is_empty() || snippet == subject.split_whitespace().collect::<Vec<_>>().join(" ") {
        metadata()
    } else {
        snippet
    }
}

fn secondary_preview(
    attachment: Option<&str>,
    recipient: Option<&str>,
    source: impl FnOnce() -> String,
) -> String {
    attachment
        .into_iter()
        .chain(recipient)
        .map(str::trim)
        .find(|value| !value.is_empty())
        .map_or_else(source, str::to_owned)
}

impl Shell {
    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_message_preview(&self, id: &str) -> Option<String> {
        let row = self
            .state
            .messages
            .iter()
            .find(|row| row.message_id == id)?;
        Some(message_preview(&row.snippet, &row.subject, || {
            self.row_preview_metadata(row)
        }))
    }

    #[allow(clippy::too_many_lines, reason = "每行三条视觉基线按读取次序声明")]
    pub(super) fn message_row(
        &self,
        row: &MessageEnvelopeDto,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl gpui_kit::IntoElement + use<> {
        let mail = MailSelection::from(row);
        let id = &mail.id;
        let selected = self.reading.as_ref().is_some_and(|r| r.mail.id == *id);
        let checked = self.state.checked.contains(id);
        let focus = self.mail_row_focus(id, cx);
        let focused = focus.contains_focused(window, cx);
        let t = self.theme;
        let compact = self.density == ListDensity::Compact;
        let preview = if compact {
            String::new()
        } else {
            message_preview(&row.snippet, &row.subject, || {
                self.row_preview_metadata(row)
            })
        };
        let importance = row
            .importance
            .and_then(|score| t.importance(usize::from(score)));
        let badges = div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap(px(SPACING[1]))
            .when_some(importance, |el, (color, _)| {
                let label = self
                    .i18n
                    .text("native.ui.importanceScore")
                    .replace("{score}", &row.importance.unwrap_or_default().to_string());
                el.child(ui::tooltip(
                    div().id("row-importance").child(ui::importance_flag(color)),
                    label,
                ))
            })
            .children(
                [
                    (row.pinned, IconName::Pin, t.muted),
                    (row.has_attachment, IconName::Paperclip, t.muted),
                ]
                .into_iter()
                .filter(|(enabled, _, _)| *enabled)
                .map(|(_, name, color)| icon(name, 13., color)),
            )
            .when(row.flagged, |el| {
                el.child(
                    div()
                        .when(self.writable(), |el| {
                            el.group_hover("mail-row", Styled::invisible)
                                .when(focused, Styled::invisible)
                        })
                        .child(icon(IconName::StarFill, 13., t.warning)),
                )
            })
            .when(row.is_vip, |el| {
                el.child(ui::badge(self.i18n.text("native.ui.vip"), t.warning, t))
            })
            .when_some(
                self.state.labels.get(id).and_then(|labels| labels.first()),
                |el, label| el.child(ui::badge(label.clone(), t.muted, t).max_w(px(56.))),
            );
        let code = row.extracted_code.clone().map(|code| {
            Self::on_control(
                ui::chip("copy-code", self.i18n.text("native.ui.copyCode"), true, t)
                    .h(px(20.))
                    .flex_shrink_0()
                    .child(icon(IconName::Copy, 12., t.muted)),
                move |this, _, cx| {
                    cx.stop_propagation();
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(code.clone()));
                    this.report(this.i18n.text("native.ui.copiedCode").to_owned(), cx);
                },
                cx,
            )
        });
        let date = row
            .date_epoch
            .and_then(|epoch| chrono::DateTime::from_timestamp(epoch, 0))
            .map(|utc| {
                let local = utc.with_timezone(&chrono::Local);
                self.i18n.short_mail_date(
                    local.date_naive(),
                    local.time(),
                    chrono::Local::now().date_naive(),
                )
            })
            .unwrap_or_default();
        let date = div()
            .flex()
            .items_center()
            .justify_end()
            .h(px(ui::ROW_LEAD_HEIGHT))
            .flex_shrink_0()
            .text_size(px(FONT_SIZES[0]))
            .text_color(rgb(t.muted))
            .child(date);
        let date_and_actions = if self.writable() && width >= 350. {
            div()
                .flex()
                .items_center()
                .gap(px(SPACING[1]))
                .flex_shrink_0()
                .child(self.row_actions(&mail, focused, false, cx))
                .child(date)
        } else if self.writable() {
            div()
                .relative()
                .flex()
                .items_center()
                .justify_end()
                .h(px(ui::ROW_LEAD_HEIGHT))
                .min_w(px(ui::ROW_ACTIONS_WIDTH))
                .flex_shrink_0()
                .children((!focused).then(|| date.group_hover("mail-row", Styled::invisible)))
                .child(self.row_actions(&mail, focused, true, cx))
        } else {
            date
        };
        let select = self
            .icon_button(
                format!("check-{id}"),
                self.i18n.text(if checked {
                    "native.ui.unselectMessage"
                } else {
                    "native.ui.selectMessage"
                }),
                if checked {
                    IconName::SquareCheck
                } else {
                    IconName::Square
                },
                {
                    let id = id.clone();
                    move |this, _, cx| {
                        cx.stop_propagation();
                        this.check(&id, cx);
                    }
                },
                cx,
            )
            .size(px(24.))
            .aria_selected(checked)
            .when(self.state.checked.is_empty() && !focused, |el| {
                el.invisible().group_hover("mail-row", Styled::visible)
            });
        let (subject_code, snippet_code) = if compact { (code, None) } else { (None, code) };
        let item = div()
            .id(format!("message-{id}"))
            .track_focus(&focus)
            .role(gpui_kit::Role::ListItem)
            .aria_label(if mail.subject.is_empty() {
                self.i18n.text("mail.noSubject").to_owned()
            } else {
                mail.subject.clone()
            })
            .group("mail-row")
            .h(px(if compact { 58. } else { 74. }))
            .w_full()
            .flex()
            .items_center()
            .gap(px(SPACING[0]))
            .pr(px(SPACING[2]))
            .bg(rgb(if selected { t.selected } else { t.surface }))
            .hover(move |s| s.bg(rgb(if selected { t.selected } else { t.secondary })))
            .border_l(px(3.))
            .border_t_1()
            .border_r_1()
            .border_b_1()
            .border_color(rgb(t.border_soft))
            .when(focused, |row| row.border_color(rgb(t.ring)))
            .overflow_hidden()
            .when(selected && !focused, |el| {
                el.child(
                    div()
                        .w(px(3.))
                        .h_full()
                        .flex_shrink_0()
                        .bg(rgb(t.primary))
                        .absolute()
                        .left_0()
                        .top_0(),
                )
            })
            .child(div().ml(px(3.)).child(select))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .h(px(ui::ROW_LEAD_HEIGHT))
                            .items_center()
                            .gap(px(SPACING[1]))
                            .child(
                                div()
                                    .size(px(6.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .when(!row.seen, |el| el.bg(rgb(t.unread))),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .text_size(px(FONT_SIZES[2]))
                                    .when(!row.seen, |el| el.font_weight(FontWeight::SEMIBOLD))
                                    .child(mail.sender.clone()),
                            )
                            .child(date_and_actions),
                    )
                    .child(
                        div()
                            .flex()
                            .h(px(20.))
                            .min_w_0()
                            .items_center()
                            .gap(px(SPACING[1]))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .text_size(px(FONT_SIZES[2]))
                                    .when(!row.seen, |el| el.font_weight(FontWeight::SEMIBOLD))
                                    .child(if row.subject.is_empty() {
                                        tr(self.i18n, "无主题", "No subject").to_owned()
                                    } else {
                                        row.subject.clone()
                                    }),
                            )
                            .child(badges)
                            .children(subject_code),
                    )
                    .when(
                        !compact && (!preview.is_empty() || snippet_code.is_some()),
                        |el| {
                            el.child(
                                div()
                                    .flex()
                                    .h(px(20.))
                                    .items_center()
                                    .gap(px(SPACING[1]))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .truncate()
                                            .text_size(px(FONT_SIZES[1]))
                                            .text_color(rgb(t.muted))
                                            .child(preview),
                                    )
                                    .children(snippet_code),
                            )
                        },
                    ),
            );
        #[cfg(feature = "ui-harness")]
        let item = item
            .relative()
            .child(crate::harness::row_target(id, &focus));
        let next_id = id.clone();
        let previous_id = id.clone();
        let drag = super::drag_mail::MailDrag::Messages(self.drag_selection(&mail));
        let label = if checked && self.state.checked.len() > 1 {
            format!(
                "{} {}",
                self.state.checked.len(),
                tr(self.i18n, "封邮件", "messages")
            )
        } else {
            format!(
                "{} · {}",
                tr(self.i18n, "1 封邮件", "1 message"),
                mail.subject
            )
        };
        let context_row = mail.clone();
        let item = ui::context_menu::row_trigger(
            item,
            move |this, _, _| this.row_context_menu(&context_row),
            cx,
        );
        self.drag_source(item, drag, label, cx)
            .cursor_pointer()
            .on_action(
                cx.listener(move |this, _: &actions::NextMessage, window, cx| {
                    this.step_row_focus(&next_id, false, window, cx);
                }),
            )
            .on_action(
                cx.listener(move |this, _: &actions::PrevMessage, window, cx| {
                    this.step_row_focus(&previous_id, true, window, cx);
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if matches!(event, ClickEvent::Keyboard(key) if key.button == KeyboardButton::Space)
                {
                    this.check(&mail.id, cx);
                    return;
                }
                if this
                    .state
                    .folders
                    .get(&mail.account_id)
                    .into_iter()
                    .flatten()
                    .any(|folder| {
                        folder.folder_id == mail.folder_id
                            && folder.special_use.as_deref() == Some("drafts")
                    })
                    && this.writable()
                {
                    this.resume_draft(mail.account_id.clone(), &mail.id, window, cx);
                } else {
                    this.open_list_mail(mail.clone(), window, cx);
                }
            }))
    }

    fn row_preview_metadata(&self, row: &MessageEnvelopeDto) -> String {
        let reading = self
            .reading
            .as_ref()
            .filter(|reading| reading.mail.id == row.message_id);
        let attachment = row.first_attachment_name.as_deref().or_else(|| {
            reading
                .and_then(|reading| {
                    reading
                        .attachments
                        .iter()
                        .find(|attachment| !attachment.name.trim().is_empty())
                })
                .map(|attachment| attachment.name.as_str())
        });
        let recipient = reading
            .and_then(|reading| reading.headers.as_ref())
            .and_then(|headers| headers.to.first())
            .map(|recipient| {
                recipient
                    .display_name
                    .as_deref()
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or(&recipient.address)
            });
        secondary_preview(attachment, recipient, || self.row_preview_source(row))
    }

    fn row_preview_source(&self, row: &MessageEnvelopeDto) -> String {
        if matches!(&self.query.scope, crate::state::MailScope::Folder(id) if id == &row.folder_id)
        {
            String::new()
        } else {
            let folder = self.folder_label(&row.folder_id);
            if self.state.accounts.len() > 1
                && let Some(account) = self
                    .state
                    .accounts
                    .iter()
                    .find(|account| account.account_id == row.account_id)
            {
                let name = if account.display_name.is_empty() {
                    &account.email
                } else {
                    &account.display_name
                };
                return format!("{name} · {folder}");
            }
            folder
        }
    }

    fn mail_row_focus(&self, id: &str, cx: &Context<Self>) -> FocusHandle {
        self.row_focus
            .borrow_mut()
            .entry(id.to_owned())
            .or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone()
    }

    fn step_row_focus(
        &self,
        id: &str,
        previous: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        let rows = self.visible_rows();
        let Some(position) = rows
            .iter()
            .position(|&index| self.state.messages[index].message_id == id)
        else {
            return;
        };
        let next = if previous {
            position.saturating_sub(1)
        } else {
            (position + 1).min(rows.len() - 1)
        };
        self.list_scroll
            .scroll_to_item(next, gpui_kit::ScrollStrategy::Nearest);
        self.mail_row_focus(&self.state.messages[rows[next]].message_id, cx)
            .focus(window, cx);
    }

    fn row_actions(
        &self,
        mail: &MailSelection,
        focused: bool,
        overlay: bool,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        div()
            .when(overlay, |el| el.absolute().right_0().top(px(-2.)))
            .flex()
            .gap(px(ui::ICON_GROUP_GAP))
            .rounded(px(6.))
            .bg(rgb(t.surface_raised))
            .when(!focused, |el| {
                el.invisible().group_hover("mail-row", Styled::visible)
            })
            .children(
                [
                    (
                        "row-archive",
                        "shortcuts.archive",
                        IconName::Archive,
                        Some(Operation::Archive),
                    ),
                    ("row-delete", "shortcuts.delete", IconName::Trash, None),
                    (
                        "row-star",
                        if mail.starred {
                            "native.ui.removeStar"
                        } else {
                            "native.ui.addStar"
                        },
                        if mail.starred {
                            IconName::StarFill
                        } else {
                            IconName::Star
                        },
                        Some(Operation::Star(!mail.starred)),
                    ),
                    (
                        "row-read",
                        if mail.seen {
                            "native.ui.markUnread"
                        } else {
                            "native.ui.markRead"
                        },
                        if mail.seen {
                            IconName::Mail
                        } else {
                            IconName::MailOpen
                        },
                        Some(Operation::Read(!mail.seen)),
                    ),
                ]
                .into_iter()
                .map(|(id, label, icon, op)| {
                    let mail = mail.clone();
                    let control = Self::on_control(
                        ui::ghost_icon_color(
                            id,
                            self.i18n.text(label),
                            icon,
                            if icon == IconName::StarFill {
                                t.warning
                            } else {
                                t.foreground
                            },
                            t,
                        ),
                        move |this, w, cx| {
                            cx.stop_propagation();
                            if let Some(op) = &op {
                                this.operate(op.clone(), vec![mail.clone()], w, cx);
                            } else {
                                this.show_overlay(
                                    super::overlays::Overlay::Delete(vec![mail.clone()]),
                                    w,
                                    cx,
                                );
                            }
                        },
                        cx,
                    );
                    #[cfg(feature = "ui-harness")]
                    let control = {
                        use gpui_kit::IntoElement as _;
                        if icon == IconName::StarFill {
                            crate::harness::control_target("hover-remove-star", control)
                                .into_any_element()
                        } else {
                            control.into_any_element()
                        }
                    };
                    control
                }),
            )
    }

    pub(super) fn check(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.state.checked.remove(id) {
            self.state.checked.insert(id.to_owned());
        }
        cx.notify();
    }
}

#[cfg(test)]
mod preview_tests {
    use super::{message_preview, secondary_preview};

    #[test]
    fn attachment_precedes_recipient_and_cross_folder_source() {
        assert_eq!(
            secondary_preview(Some("report.pdf"), Some("Casey"), || "Source".into()),
            "report.pdf"
        );
        assert_eq!(
            secondary_preview(Some(" "), Some("Casey"), || "Source".into()),
            "Casey"
        );
        assert_eq!(secondary_preview(None, None, || "Source".into()), "Source");
        assert!(secondary_preview(None, None, String::new).is_empty());
    }

    #[test]
    fn empty_and_duplicate_previews_use_metadata() {
        assert_eq!(
            message_preview("  \n", "Status", || "Work · Inbox".into()),
            "Work · Inbox"
        );
        assert_eq!(
            message_preview("Status", "Status", || "Inbox".into()),
            "Inbox"
        );
        assert_eq!(
            message_preview("Hello\n world", "Status", || panic!("real preview wins")),
            "Hello world"
        );
    }
}
