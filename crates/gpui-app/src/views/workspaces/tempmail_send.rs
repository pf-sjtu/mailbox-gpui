//! 个人临时邮箱显式发送、状态核验与恢复。

use gpui_kit::{Context, Div, ParentElement, Window};
use mailbox_service::{dtos::TempMailSendRequestDto, tempmail::temp_mail_send};
use uuid::Uuid;

use super::{
    WorkspacesView,
    logic::personal_mode,
    widgets::{FieldSpec, optional, row},
};

#[derive(Clone)]
pub(super) struct FrozenSend {
    pub(super) address: String,
    sender: String,
    intent: String,
    recipient: String,
    subject: String,
    body: String,
    status: SendStatus,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SendStatus {
    Unknown,
    NotSent,
    InProgress,
}

#[derive(Clone, Copy)]
enum SendAction {
    Send,
    Check,
    Recover,
}

impl WorkspacesView {
    pub(super) fn compose_temp(
        &mut self,
        recipient: String,
        subject: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(address) = self.temp.selected.clone() else {
            return;
        };
        let Some(sender) = self.temp.address_label().map(str::to_owned) else {
            return;
        };
        self.form(
            self.text("撰写临时邮件", "Compose temporary email"),
            sender.clone(),
            self.text("发送", "Send"),
            vec![
                FieldSpec::line(self.text("收件人", "Recipient"), recipient),
                FieldSpec::line(self.text("主题", "Subject"), subject),
                FieldSpec::area(self.text("正文", "Message body"), ""),
            ],
            move |this, values, w, cx| {
                let Some(recipient) = optional(&values[0])
                    .filter(|s| s.contains('@') && !s.contains(char::is_whitespace))
                else {
                    this.tell(
                        this.text(
                            "请输入一个完整的收件地址",
                            "Enter one complete recipient address",
                        ),
                        true,
                        cx,
                    );
                    return;
                };
                if this.temp.send.is_some() || this.temp.selected.as_ref() != Some(&address) {
                    return;
                }
                let draft = FrozenSend {
                    address: address.clone(),
                    sender: sender.clone(),
                    intent: Uuid::new_v4().to_string(),
                    recipient,
                    subject: values[1].trim().to_owned(),
                    body: values[2].clone(),
                    status: SendStatus::Unknown,
                };
                this.dispatch_temp(draft, SendAction::Send, w, cx);
            },
            window,
            cx,
        );
    }

    fn dispatch_temp(
        &mut self,
        mut draft: FrozenSend,
        action: SendAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !personal_mode(self.temp.mode)
            || !self.idle()
            || (!matches!(action, SendAction::Check) && !self.writable())
        {
            return;
        }
        let request = TempMailSendRequestDto {
            send_intent_id: Some(draft.intent.clone()),
            confirm_previous_not_sent: matches!(action, SendAction::Recover),
            check_intent_only: matches!(action, SendAction::Check),
            temp_address_id: draft.address.clone(),
            worker_base_url: None,
            from_name: None,
            to_name: None,
            to_mail: draft.recipient.clone(),
            subject: draft.subject.clone(),
            is_html: false,
            content: draft.body.clone(),
        };
        self.close_dialog(window, cx);
        if !matches!(action, SendAction::Check) {
            draft.status = SendStatus::Unknown;
        }
        self.temp.send = Some(draft);
        self.run(
            async move { Ok(temp_mail_send(request).await) },
            move |this, result, w, cx| match result {
                Ok(result) if result.status == "ok" => {
                    this.temp.send = None;
                    this.refresh(true, w, cx);
                    this.tell(this.text("发送已确认", "Send confirmed"), false, cx);
                }
                Ok(result) => this.tell(
                    format!(
                        "{} · {}",
                        this.text("发送状态", "Send status"),
                        result.status
                    ),
                    false,
                    cx,
                ),
                Err(error) => {
                    if let Some(draft) = &mut this.temp.send {
                        draft.status = if error.starts_with("TEMPMAIL_INTENT_NOT_FOUND")
                            || error.starts_with("TEMPMAIL_INTENT_REJECTED")
                        {
                            SendStatus::NotSent
                        } else if error.starts_with("TEMPMAIL_SEND_IN_PROGRESS") {
                            SendStatus::InProgress
                        } else {
                            SendStatus::Unknown
                        };
                    }
                    this.tell(error, true, cx);
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn render_temp_recovery(&self, draft: &FrozenSend, cx: &Context<Self>) -> Div {
        let draft = draft.clone();
        let check = draft.clone();
        let can_recover = self.writable() && draft.status == SendStatus::NotSent;
        self.card().child(self.hint(format!("{} · {} → {}", self.text("待核验的发信", "Pending send verification"), draft.sender, draft.recipient)))
            .child(row()
                .child(self.button("temp-send-check", self.text("查询状态", "Check status"), false, self.idle(),
                    move |this, w, cx| this.dispatch_temp(check.clone(), SendAction::Check, w, cx), cx))
                .child(self.button("temp-send-recover", self.text("恢复发送", "Resume send"), false,
                    self.writable() && draft.status != SendStatus::InProgress,
                    move |this, w, cx| {
                        let draft = draft.clone();
                        let warning = if can_recover {
                            this.text("核对收件人和原发送结果后，才执行恢复。", "Verify the recipient and the previous result before resuming.")
                        } else {
                            this.text("只有在你已通过其他方式确认上一笔没有发出时，才可继续。",
                                "Continue only if you independently verified that the previous attempt did not send.")
                        };
                        this.form(this.text("确认前次未发出", "Confirm the previous attempt did not send"),
                            format!("{warning} · {} → {}", draft.sender, draft.recipient), this.text("确认未发出并发送", "Confirm and send"),
                            vec![], move |this, _, w, cx| this.dispatch_temp(draft.clone(), SendAction::Recover, w, cx), w, cx);
                    }, cx)))
    }
}
