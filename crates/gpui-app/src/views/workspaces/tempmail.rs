//! 个人临时地址、收件箱及已发送列表。

#[cfg(feature = "ui-harness")]
mod harness_b4;
mod render;

use gpui_kit::{App, Context, Window};
use mailbox_service::{
    dtos::{
        TempMailAddressDto, TempMailAddressSearchRequestDto, TempMailConfigStatusDto,
        TempMailCreateRequestDto, TempMailDeleteRequestDto, TempMailFetchRequestDto,
        TempMailMessageDetailRequestDto, TempMailMessageDto, TempMailPinAddressRequestDto,
        TempMailSendboxRequestDto, TempMailSentDto,
    },
    tempmail::{
        temp_mail_address_delete, temp_mail_address_search, temp_mail_create_address,
        temp_mail_fetch, temp_mail_message_detail, temp_mail_pin_address, temp_mail_sendbox,
        tempmail_config_status,
    },
};

use super::{
    WorkspacesView,
    logic::{TempMode, personal_mode},
    tempmail_global::TempBody,
    tempmail_send::FrozenSend,
    widgets::{FieldSpec, optional},
};

#[derive(Default)]
pub(super) struct PersonalInbox {
    pub(super) config: Option<TempMailConfigStatusDto>,
    pub(super) mode: TempMode,
    pub(super) selected: Option<String>,
    selected_label: Option<String>,
    pub(super) body: Option<TempBody>,
    pub(super) send: Option<FrozenSend>,
    query: String,
    pub(super) total: i64,
    offset: u32,
    pub(super) addresses: Vec<TempMailAddressDto>,
    inbox: Vec<TempMailMessageDto>,
    inbox_error: Option<String>,
    sent: Vec<TempMailSentDto>,
    sent_error: Option<String>,
    sent_view: bool,
}

impl PersonalInbox {
    pub(super) fn configured(&self) -> bool {
        self.config.as_ref().is_some_and(|config| {
            config.has_admin_password
                && config
                    .worker_domain
                    .as_ref()
                    .is_some_and(|domain| !domain.trim().is_empty())
        })
    }

    pub(super) fn admin_allowed(&self) -> bool {
        self.configured()
            && self
                .config
                .as_ref()
                .is_some_and(|config| config.global_inbox_enabled)
    }

    pub(super) fn search_query(&self) -> &str {
        &self.query
    }

    pub(super) fn address_label(&self) -> Option<&str> {
        self.selected_label.as_deref()
    }

    pub(super) fn release_body(&mut self, cx: &mut App) {
        if let Some(body) = self.body.take() {
            body.reader.release_images(cx);
        }
    }
}

const ADDRESS_PAGE: u32 = 30;
const MESSAGE_PAGE: u32 = 50;

impl WorkspacesView {
    fn personal(&self) -> bool {
        personal_mode(self.temp.mode) && self.idle()
    }

    fn personal_write(&self) -> bool {
        self.personal() && self.writable() && self.temp.configured()
    }

    pub(super) fn refresh_temp(
        &mut self,
        manual: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.read_blocking(
            tempmail_config_status,
            move |this, status, w, cx| {
                this.temp.config = Some(status);
                if personal_mode(this.temp.mode) {
                    this.load_personal(manual, w, cx);
                } else if manual && this.temp.admin_allowed() {
                    this.load_global(this.global.offset, w, cx);
                }
            },
            window,
            cx,
        );
    }

    pub(super) fn load_personal(
        &mut self,
        load_messages: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.personal() || !self.temp.configured() {
            return;
        }
        let request = TempMailAddressSearchRequestDto {
            query: optional(&self.temp.query),
            limit: Some(ADDRESS_PAGE),
            offset: Some(self.temp.offset),
        };
        self.read(
            temp_mail_address_search(request),
            move |this, page, w, cx| {
                this.temp.addresses = page.items;
                this.temp.total = page.total;
                if load_messages && this.temp.selected.is_some() {
                    this.load_temp_messages(w, cx);
                }
            },
            window,
            cx,
        );
    }

    fn load_temp_messages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.personal() {
            return;
        }
        let Some(id) = self.temp.selected.clone() else {
            return;
        };
        self.run(
            async move {
                Ok(tokio::join!(
                    temp_mail_fetch(TempMailFetchRequestDto {
                        temp_address_id: id.clone(),
                        worker_base_url: None,
                        limit: Some(MESSAGE_PAGE),
                        offset: None,
                    }),
                    temp_mail_sendbox(TempMailSendboxRequestDto {
                        temp_address_id: id,
                        worker_base_url: None,
                        limit: Some(MESSAGE_PAGE),
                        offset: None,
                    }),
                ))
            },
            |this, (inbox, sent), _, _| {
                this.temp.inbox_error = match inbox {
                    Ok(inbox) => {
                        this.temp.inbox = inbox;
                        None
                    }
                    Err(error) => Some(error),
                };
                this.temp.sent_error = match sent {
                    Ok(sent) => {
                        this.temp.sent = sent;
                        None
                    }
                    Err(error) => Some(error),
                };
                this.list_details_open = false;
            },
            window,
            cx,
        );
    }

    fn select_temp(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.personal() {
            return;
        }
        if self.temp.selected.as_ref() != Some(&id) {
            self.temp.selected_label = self
                .temp
                .addresses
                .iter()
                .find(|address| address.id == id)
                .map(|address| address.address.clone());
            self.temp.selected = Some(id);
            self.temp.inbox.clear();
            self.temp.sent.clear();
            self.temp.inbox_error = None;
            self.temp.sent_error = None;
            self.temp.sent_view = false;
            self.temp.release_body(cx);
        }
        self.load_temp_messages(window, cx);
    }

    fn temp_detail(&mut self, mail_id: i64, window: &mut Window, cx: &mut Context<Self>) {
        if !self.personal() {
            return;
        }
        let Some(id) = self.temp.selected.clone() else {
            return;
        };
        self.run(
            temp_mail_message_detail(TempMailMessageDetailRequestDto {
                temp_address_id: id,
                mail_id,
                worker_base_url: None,
            }),
            |this, detail, _, cx| {
                this.temp.release_body(cx);
                this.temp.body = Some(TempBody::from_detail(detail));
            },
            window,
            cx,
        );
    }

    fn create_temp(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form(
            self.text("新建临时地址", "New temporary address"),
            "",
            self.text("创建", "Create"),
            vec![
                FieldSpec::line(self.text("前缀", "Prefix"), ""),
                FieldSpec::line(self.text("域名", "Domain"), ""),
                FieldSpec::line(self.text("标签", "Label"), ""),
            ],
            |this, values, w, cx| {
                if !this.personal_write() {
                    return;
                }
                let request = TempMailCreateRequestDto {
                    worker_base_url: None,
                    name: optional(&values[0]),
                    domain: optional(&values[1]),
                    label: optional(&values[2]),
                };
                this.run(
                    temp_mail_create_address(request),
                    |this, address, w, cx| {
                        this.temp.query.clear();
                        this.clear_search_value(w, cx);
                        this.temp.offset = 0;
                        this.temp.selected = Some(address.id);
                        this.temp.selected_label = Some(address.address);
                        this.temp.release_body(cx);
                        this.temp.inbox.clear();
                        this.temp.sent.clear();
                        this.done(this.text("地址已创建", "Address created"), w, cx);
                        this.load_personal(true, w, cx);
                    },
                    w,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    pub(super) fn search_temp(
        &mut self,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.temp.query = query;
        self.temp.offset = 0;
        self.load_personal(false, window, cx);
    }

    fn delete_temp(
        &mut self,
        id: String,
        address: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.form(
            self.text("删除临时地址", "Delete temporary address"),
            format!(
                "{}: {address} · {}",
                self.snapshot.i18n.text("native.b3.remoteAddress1"),
                self.snapshot
                    .i18n
                    .text("native.b3.deletionCannotBeUndoneFromMailbox")
            ),
            self.text("确认删除", "Delete address"),
            vec![],
            move |this, _, w, cx| {
                if !this.personal_write() {
                    return;
                }
                let id = id.clone();
                this.run(
                    temp_mail_address_delete(TempMailDeleteRequestDto { id: id.clone() }),
                    move |this, deleted, w, cx| {
                        if !deleted {
                            this.tell(this.text("地址未删除", "Address was not deleted"), true, cx);
                            return;
                        }
                        if this.temp.selected.as_ref() == Some(&id) {
                            this.temp.selected = None;
                            this.temp.selected_label = None;
                            this.temp.release_body(cx);
                            this.temp.inbox.clear();
                            this.temp.sent.clear();
                        }
                        this.temp.offset = 0;
                        this.done(this.text("地址已删除", "Address deleted"), w, cx);
                        this.load_personal(false, w, cx);
                    },
                    w,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    fn pin_temp(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.personal_write() {
            return;
        }
        self.run(
            temp_mail_pin_address(TempMailPinAddressRequestDto {
                temp_address_id: id,
            }),
            |this, result, w, cx| {
                this.tell(
                    format!(
                        "{} · {}",
                        this.text("已保留到邮箱", "Kept in mailbox"),
                        result.address
                    ),
                    false,
                    cx,
                );
                this.load_personal(false, w, cx);
            },
            window,
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{PersonalInbox, TempMailConfigStatusDto};

    #[test]
    fn admin_requires_both_credentials_and_independent_read_permission() {
        let mut inbox = PersonalInbox::default();
        assert!(!inbox.configured());
        assert!(!inbox.admin_allowed());
        inbox.config = Some(TempMailConfigStatusDto {
            global_inbox_enabled: true,
            worker_domain: Some("worker.example.test".to_owned()),
            email_domain: None,
            has_admin_password: false,
            auto_grant_send: false,
            auto_grant_balance: 0,
        });
        assert!(!inbox.admin_allowed());
        let config = inbox.config.as_mut().unwrap();
        config.has_admin_password = true;
        config.global_inbox_enabled = false;
        assert!(inbox.configured());
        assert!(!inbox.admin_allowed());
        inbox.config.as_mut().unwrap().global_inbox_enabled = true;
        assert!(inbox.admin_allowed());
    }
}
