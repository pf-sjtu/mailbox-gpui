//! 选中临时地址的邮件、正文与操作。
use super::super::TempBody;
use super::WorkspacesView;
use crate::{
    actions::catalog::ActionId as Id,
    views::{
        ui::{self, view_state},
        workspaces::{
            logic::verification_code,
            row_target::{self, ToolObject, ToolRowScope, ToolTarget},
            widgets::{column, row},
        },
    },
};
use gpui_kit::{Context, Div, IntoElement, ParentElement, Styled, div};
use mailbox_service::dtos::{TempMailMessageDto, TempMailSentDto};

impl WorkspacesView {
    #[expect(
        clippy::too_many_lines,
        reason = "视图按阅读顺序声明控件、状态和对应动作"
    )]
    pub(super) fn render_temp_messages(&self, cx: &Context<Self>) -> Div {
        let sent = self.temp.sent_view;
        let theme = self.snapshot.theme;
        let (has_rows, error) = if sent {
            (!self.temp.sent.is_empty(), self.temp.sent_error.as_deref())
        } else {
            (
                !self.temp.inbox.is_empty(),
                self.temp.inbox_error.as_deref(),
            )
        };
        self.card()
            .children(
                self.temp
                    .address_label()
                    .map(|label| self.heading(label.to_owned()).truncate()),
            )
            .children(
                self.temp
                    .selected
                    .as_deref()
                    .zip(self.temp.address_label())
                    .map(|(id, address)| self.address_actions(id, address, cx)),
            )
            .child(
                row()
                    .child(self.on_control(
                        ui::segment("temp-inbox", self.text("收件箱", "Inbox"), !sent, theme),
                        self.idle(),
                        |this, _, cx| {
                            this.temp.sent_view = false;
                            this.temp.release_body(cx);
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(self.on_control(
                        ui::segment("temp-sent", self.text("已发送", "Sent"), sent, theme),
                        self.idle(),
                        |this, _, cx| {
                            this.temp.sent_view = true;
                            this.temp.release_body(cx);
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(self.button(
                        "temp-compose",
                        self.text("撰写", "Compose"),
                        false,
                        self.personal_write() && self.temp.send.is_none(),
                        |this, w, cx| this.compose_temp(String::new(), String::new(), w, cx),
                        cx,
                    )),
            )
            .children(
                self.temp
                    .send
                    .as_ref()
                    .map(|send| self.render_temp_recovery(send, cx)),
            )
            .children(
                match view_state::ListState::from_load(has_rows, !self.idle(), error.is_some()) {
                    view_state::ListState::Content if error.is_none() => None,
                    view_state::ListState::Loading => {
                        Some(self.hint(self.snapshot.i18n.text("native.b3.loadingMail")))
                    }
                    view_state::ListState::Failed | view_state::ListState::Content => Some(
                        self.read_failure(
                            self.snapshot
                                .i18n
                                .text("native.b3.couldntLoadTemporaryMail"),
                            self.snapshot
                                .i18n
                                .text("native.b3.theCurrentMessageListForThisAddressCouldnt"),
                            error,
                            Self::load_temp_messages,
                            cx,
                        ),
                    ),
                    view_state::ListState::Empty => Some(view_state::empty(
                        self.snapshot.i18n.text("native.b3.noTemporaryMailHere"),
                        if sent {
                            self.snapshot
                                .i18n
                                .text("native.b3.noMailHasBeenSentFromThisAddress")
                        } else {
                            self.snapshot
                                .i18n
                                .text("native.b3.noMailHasArrivedAtThisAddress")
                        },
                        self.button(
                            "temp-reload-messages",
                            self.snapshot.i18n.text("native.b3.refreshMail"),
                            false,
                            self.idle(),
                            Self::load_temp_messages,
                            cx,
                        )
                        .into_any_element(),
                        theme,
                    )),
                },
            )
            .children(if sent {
                self.temp
                    .sent
                    .iter()
                    .map(|mail| self.render_temp_sent(mail, cx))
                    .collect::<Vec<_>>()
            } else {
                self.temp
                    .inbox
                    .iter()
                    .map(|mail| self.render_temp_message(mail, cx))
                    .collect()
            })
            .children(self.temp.body.as_ref().map(|body| {
                let sender = body.sender.clone();
                let subject = if body
                    .subject
                    .get(..3)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("re:"))
                {
                    body.subject.clone()
                } else {
                    format!("Re: {}", body.subject)
                };
                column()
                    .child(self.render_temp_body(body, false, cx))
                    .children((!sent && self.temp.send.is_none()).then(|| {
                        self.button(
                            "temp-reply",
                            self.text("回复", "Reply"),
                            false,
                            self.personal_write(),
                            move |this, w, cx| {
                                this.compose_temp(sender.clone(), subject.clone(), w, cx);
                            },
                            cx,
                        )
                    }))
            }))
    }

    fn render_temp_message(&self, mail: &TempMailMessageDto, cx: &Context<Self>) -> Div {
        let id = mail.id;
        let code = mail
            .codes
            .first()
            .map(String::as_str)
            .or_else(|| verification_code(&mail.subject))
            .map(str::to_owned);
        let scope = ToolRowScope::single(ToolTarget::new(
            ToolObject::TempInboxMail,
            id.to_string(),
            self.temp.selected.clone(),
        ));
        let mut items =
            vec![
                self.menu_item(Id::OpenTempMail, self.idle(), cx, move |this, w, cx| {
                    this.temp_detail(id, w, cx);
                }),
            ];
        if let Some(code) = code.clone() {
            items.push(
                self.menu_item(Id::CopyCode, self.idle(), cx, move |this, _, cx| {
                    this.copy(code.clone(), cx);
                }),
            );
        }
        let from = mail.source.trim();
        let from = from
            .strip_suffix('>')
            .and_then(|source| source.rsplit_once('<'))
            .map_or(from, |(_, address)| address.trim());
        if from.contains('@') && !from.contains(char::is_whitespace) {
            let recipient = from.to_owned();
            let subject = if mail
                .subject
                .get(..3)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("re:"))
            {
                mail.subject.clone()
            } else {
                format!("Re: {}", mail.subject)
            };
            let address = self.temp.selected.clone();
            items.push(self.menu_item(
                Id::ReplyTempMail,
                self.personal_write() && self.temp.send.is_none(),
                cx,
                move |this, w, cx| {
                    if this.temp.selected == address
                        && this.temp.send.is_none()
                        && this.personal_write()
                    {
                        this.compose_temp(recipient.clone(), subject.clone(), w, cx);
                    }
                },
            ));
        }
        div().child(
            self.menu_row(
                row_target::anchor(row(), &scope),
                &scope,
                mail.subject.clone(),
                items,
            )
            .child(self.button(
                format!("temp-mail-{id}"),
                &mail.subject,
                false,
                self.idle(),
                move |this, w, cx| this.temp_detail(id, w, cx),
                cx,
            ))
            .child(self.hint(format!("{} · {}", mail.source, mail.created_at)))
            .children(code.map(|code| {
                self.button(
                    format!("temp-otp-{id}"),
                    format!("{} {code}", self.text("复制验证码", "Copy code")),
                    false,
                    self.idle(),
                    move |this, _, cx| this.copy(code.clone(), cx),
                    cx,
                )
            })),
        )
    }

    fn render_temp_sent(&self, mail: &TempMailSentDto, cx: &Context<Self>) -> Div {
        let body = mail.content.clone().unwrap_or_default();
        let html = mail.is_html.unwrap_or(false);
        let sender = mail.to_mail.clone();
        let subject = mail.subject.clone();
        let open = move |this: &mut Self, _: &mut gpui_kit::Window, cx: &mut Context<Self>| {
            this.temp.release_body(cx);
            this.temp.body = Some(TempBody::new(
                sender.clone(),
                subject.clone(),
                body.clone(),
                html,
                None,
            ));
            cx.notify();
        };
        let scope = ToolRowScope::single(ToolTarget::new(
            ToolObject::TempSentMail,
            mail.id.to_string(),
            self.temp.selected.clone(),
        ));
        let items = vec![self.menu_item(Id::OpenTempMail, self.idle(), cx, open.clone())];
        div().child(
            self.menu_row(
                row_target::anchor(row(), &scope),
                &scope,
                mail.subject.clone(),
                items,
            )
            .child(self.button(
                format!("temp-send-item-{}", mail.id),
                &mail.subject,
                false,
                self.idle(),
                open,
                cx,
            ))
            .child(self.hint(format!("{} · {}", mail.to_mail, mail.created_at))),
        )
    }
}
