//! 新撰写、回复与编辑会话切换。
use super::{
    Pane, WorkspaceRoute,
    compose::{ComposeMode, Next},
    overlays::Overlay,
    reader::MailSelection,
    shell::Shell,
    tr,
};
use crate::{actions::Command, html_view::Mailto, state::MailQuery};
use gpui_kit::{Context, Focusable, Window};

impl Shell {
    pub(crate) fn new_mail(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.writable() {
            return;
        }
        if self.composer.is_open() {
            self.restore_editor(cx);
            return;
        }
        let mut to = Vec::new();
        let mut cc = Vec::new();
        let mut subject = String::new();
        if command != Command::ComposeNew
            && let Some(reading) = &self.reading
        {
            self.composer.account = Some(reading.mail.account_id.clone());
            self.composer.origin = Some(reading.mail.id.clone());
            let forward = command == Command::Forward;
            let prefix = if forward { "Fwd:" } else { "Re:" };
            subject = if reading
                .mail
                .subject
                .get(..prefix.len())
                .is_some_and(|part| part.eq_ignore_ascii_case(prefix))
            {
                reading.mail.subject.clone()
            } else {
                format!("{prefix} {}", reading.mail.subject)
            };
            self.composer.quoted = format!(
                "\n\n{} <{}>\n{}",
                reading.mail.sender,
                reading.mail.from_address,
                reading
                    .plain
                    .lines()
                    .map(|line| format!("> {line}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            );
            if !forward {
                if let Some(headers) = reading
                    .headers
                    .as_ref()
                    .filter(|headers| !headers.reply_to.is_empty())
                {
                    to.extend(headers.reply_to.iter().map(|email| email.address.clone()));
                } else {
                    to.push(reading.mail.from_address.clone());
                }
                if command == Command::ReplyAll
                    && let Some(headers) = &reading.headers
                {
                    let own = self
                        .state
                        .accounts
                        .iter()
                        .find(|a| a.account_id == reading.mail.account_id)
                        .map(|a| a.email.as_str());
                    for recipient in headers.to.iter().chain(&headers.cc) {
                        if !own.is_some_and(|own| own.eq_ignore_ascii_case(&recipient.address))
                            && !to
                                .iter()
                                .chain(&cc)
                                .any(|email| email.eq_ignore_ascii_case(&recipient.address))
                        {
                            cc.push(recipient.address.clone());
                        }
                    }
                }
            }
        }
        self.mailto(
            Mailto {
                to,
                cc,
                subject,
                ..Mailto::default()
            },
            window,
            cx,
        );
    }

    pub(super) fn mailto(&mut self, target: Mailto, window: &mut Window, cx: &mut Context<Self>) {
        if !self.writable() {
            return;
        }
        if self.composer.is_open() {
            self.restore_editor(cx);
            return;
        }
        let can_send = |account: &&mailbox_service::dtos::AccountDto| {
            !account.policy_read_only && !account.receive_only
        };
        let chosen = self.state.accounts.iter().filter(can_send).find(|account| {
            self.composer
                .account
                .as_ref()
                .is_none_or(|expected| expected == &account.account_id)
        });
        let Some(account) = chosen else {
            self.report(
                tr(self.i18n, "没有可发信账户", "No account can send mail").to_owned(),
                cx,
            );
            return;
        };
        self.composer.account = Some(account.account_id.clone());
        for (field, value) in [
            (&self.composer.to, target.to.join(", ")),
            (&self.composer.cc, target.cc.join(", ")),
            (&self.composer.bcc, target.bcc.join(", ")),
            (&self.composer.subject, target.subject),
        ] {
            field.update(cx, |input, cx| input.set_value(value, window, cx));
        }
        self.composer
            .body
            .update(cx, |input, cx| input.set_value(target.body, window, cx));
        self.restore_editor(cx);
        self.composer.to.focus_handle(cx).focus(window, cx);
        self.compose_catalogs(window, cx);
    }

    pub(super) fn restore_editor(&mut self, cx: &mut Context<Self>) {
        self.composer.mode = ComposeMode::Inline;
        self.route = WorkspaceRoute::Mail;
        self.layout.narrow = Pane::Reader;
        cx.notify();
    }

    pub(super) fn defer_query(
        &mut self,
        query: MailQuery,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.composer.next = Some(Next::Query(query));
        self.show_overlay(Overlay::SwitchDraft, window, cx);
    }

    pub(super) fn open_list_mail(
        &mut self,
        mail: MailSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.composer.is_visible() && self.composer.protected(cx) {
            self.composer.next = Some(Next::Read(Box::new(mail)));
            self.show_overlay(Overlay::SwitchDraft, window, cx);
            return;
        }
        if self.composer.is_visible() {
            self.composer.mode = ComposeMode::Minimized;
        }
        self.select_mail(mail, window, cx);
    }

    pub(super) fn open_notification_mail(
        &mut self,
        query: MailQuery,
        mail: MailSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.composer.is_visible() && self.composer.protected(cx) {
            self.composer.next = Some(Next::Notification(query, Box::new(mail)));
            self.show_overlay(Overlay::SwitchDraft, window, cx);
        } else {
            if self.composer.is_visible() {
                self.composer.mode = ComposeMode::Minimized;
            }
            self.apply_query(query, window, cx);
            self.select_mail(mail, window, cx);
        }
    }

    pub(super) fn proceed_switch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(next) = self.composer.next.take() {
            self.show_overlay(Overlay::None, window, cx);
            self.composer.mode = ComposeMode::Minimized;
            match next {
                Next::Route(route) => self.navigate(route, window, cx),
                Next::Setting(id, account, identity) => {
                    self.open_scoped_setting(id, account, identity, window, cx);
                }
                Next::Query(query) => self.apply_query(query, window, cx),
                Next::Read(mail) => self.select_mail(*mail, window, cx),
                Next::Notification(query, mail) => {
                    self.open_notification_mail(query, *mail, window, cx);
                }
                Next::Close => self.clear_composer(window, cx),
            }
        }
    }
}
