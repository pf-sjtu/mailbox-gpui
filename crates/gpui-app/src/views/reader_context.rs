//! 正文、地址和附件的上下文操作与纯文本剪贴板出口。
use super::{
    shell::Shell,
    tr,
    ui::context_menu::{self, Menu, MenuItem},
};
use crate::{
    actions::{
        CopyReaderText, READER_BODY_CONTEXT, READER_HEADER_CONTEXT, SelectReaderBody,
        catalog::ActionId,
    },
    html_view::{Link, Mailto},
};
use gpui_kit::{
    AnyElement, Context, Div, Element as _, InteractiveElement as _, MouseButton,
    ParentElement as _, Stateful, StatefulInteractiveElement as _, Styled as _, Window,
    base::{SelectableText, TextSelection},
    div,
};

impl Shell {
    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_compose_subject(
        &self,
    ) -> gpui_kit::Entity<gpui_kit::component::input::InputState> {
        self.composer.subject.clone()
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_reader_clipboard(&self) -> Option<&str> {
        self.reader_clipboard.as_deref()
    }
    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_reader_body_focused(&self, window: &Window) -> bool {
        self.reader_body_focus.is_focused(window)
    }
    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_link_confirmation_is_open(&self) -> bool {
        matches!(self.overlay, Some(super::overlays::Overlay::Link(_)))
    }
    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_clipboard_sentinel(&mut self) {
        self.reader_clipboard = Some("clipboard sentinel".to_owned());
    }

    pub(super) fn selectable_header(&self, id: &'static str, text: String) -> AnyElement {
        let text = SelectableText::new(format!("reader-heading-{id}"), text)
            .selection_color(self.theme.selection_bg.hsla())
            .into_any();
        #[cfg(feature = "ui-harness")]
        return div()
            .relative()
            .child(text)
            .child(
                gpui_kit::canvas(
                    |_, _, _| (),
                    move |bounds, (), _, _| {
                        crate::harness::record_polish_target(format!("header-{id}"), bounds);
                    },
                )
                .absolute()
                .inset_0(),
            )
            .into_any();
        #[cfg(not(feature = "ui-harness"))]
        text
    }

    pub(super) fn reader_header_context(
        &self,
        header: Stateful<Div>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        header
            .track_focus(&self.reader_header_focus)
            .key_context(READER_HEADER_CONTEXT)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.reader_header_focus.focus(window, cx);
                    if let Some(reading) = &this.reading {
                        reading.view.select_all(false);
                    }
                    cx.notify();
                }),
            )
            .on_action(cx.listener(|this, _: &CopyReaderText, window, cx| {
                let selected = TextSelection::selected_text(window, cx);
                this.copy_reader_text(selected, cx);
            }))
    }

    pub(super) fn reader_body_context(
        &self,
        body: AnyElement,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let body = div()
            .id("reader-selection-region")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .track_focus(&self.reader_body_focus)
            .key_context(READER_BODY_CONTEXT)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.reader_body_focus.focus(window, cx);
                    if let Some(reading) = &this.reading {
                        reading.view.select_all(false);
                    }
                    cx.notify();
                }),
            )
            .on_action(cx.listener(|this, _: &SelectReaderBody, window, cx| {
                this.select_entire_body(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CopyReaderText, window, cx| {
                this.copy_reader_selection(window, cx);
            }))
            .child(body);
        context_menu::trigger(
            body,
            |this, window, cx| this.reader_context_menu(None, window, cx),
            cx,
        )
    }

    fn select_entire_body(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(reading) = &self.reading {
            TextSelection::clear(window, cx);
            self.reader_body_focus.focus(window, cx);
            reading.view.select_all(true);
            cx.notify();
        }
    }

    fn selected_reader_text(&self, window: &mut Window, cx: &mut Context<Self>) -> String {
        self.reading
            .as_ref()
            .and_then(|reading| reading.view.all_selected_text())
            .unwrap_or_else(|| TextSelection::selected_text(window, cx))
    }

    fn copy_reader_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.selected_reader_text(window, cx);
        self.copy_reader_text(text, cx);
    }

    fn copy_reader_text(&mut self, value: String, cx: &mut Context<Self>) {
        if self.locked || value.is_empty() {
            return;
        }
        #[cfg(feature = "ui-harness")]
        {
            self.reader_clipboard = Some(value);
        }
        #[cfg(not(feature = "ui-harness"))]
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(value));
        cx.notify();
    }

    pub(super) fn reader_context_menu(
        &self,
        link: Option<&Link>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Menu {
        let selection = self.selected_reader_text(window, cx);
        let disabled = selection.is_empty();
        let mut items = vec![
            MenuItem::action(ActionId::CopyText, self.i18n, move |this, _, cx| {
                this.copy_reader_text(selection.clone(), cx);
            })
            .disabled_if(disabled, tr(self.i18n, "请先选择文字", "Select text first")),
            MenuItem::action(ActionId::SelectBody, self.i18n, |this, w, cx| {
                this.select_entire_body(w, cx);
            }),
        ];
        if let Some(address) = link.and_then(link_address) {
            items.push(MenuItem::action(
                ActionId::CopyLink,
                self.i18n,
                move |this, _, cx| this.copy_reader_text(address.clone(), cx),
            ));
        }
        Menu {
            title: String::new(),
            items,
        }
    }

    pub(super) fn sender_context_trigger(
        row: Stateful<Div>,
        address: &str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let address = address.to_owned();
        context_menu::trigger(
            row.focusable().tab_stop(true),
            move |this, _, _| this.address_context_menu(&address, true),
            cx,
        )
    }

    pub(super) fn reader_recipients(
        &self,
        recipients: &[mailbox_core::EmailAddress],
        cx: &Context<Self>,
    ) -> Div {
        use crate::theme::FONT_SIZES;
        use gpui_kit::{px, rgb};
        div()
            .flex()
            .items_center()
            .min_w_0()
            .overflow_hidden()
            .gap(px(6.))
            .text_size(px(FONT_SIZES[1]))
            .text_color(rgb(self.theme.muted))
            .child(div().flex_shrink_0().child(self.i18n.text("native.ui.to")))
            .children(recipients.iter().enumerate().map(|(index, recipient)| {
                let address = recipient.address.clone();
                let row = div()
                    .id(("reader-recipient", index))
                    .min_w_0()
                    .truncate()
                    .focusable()
                    .tab_stop(true)
                    .child(
                        SelectableText::new(("recipient-address", index), address.clone())
                            .selection_color(self.theme.selection_bg.hsla())
                            .into_any(),
                    );
                context_menu::trigger(
                    row,
                    move |this, _, _| this.address_context_menu(&address, false),
                    cx,
                )
            }))
    }

    pub(super) fn address_context_menu(&self, address: &str, sender: bool) -> Menu {
        let copy = address.to_owned();
        let recipient = address.to_owned();
        let mut items = vec![
            MenuItem::action(ActionId::CopyAddress, self.i18n, move |this, _, cx| {
                this.copy_reader_text(copy.clone(), cx);
            }),
            MenuItem::action(ActionId::WriteAddress, self.i18n, move |this, w, cx| {
                this.mailto(
                    Mailto {
                        to: vec![recipient.clone()],
                        ..Mailto::default()
                    },
                    w,
                    cx,
                );
            })
            .disabled_if(
                !self.writable(),
                tr(self.i18n, "当前不可撰写", "Compose unavailable"),
            ),
        ];
        if let Some(reading) = &self.reading {
            let owner = reading.mail.account_id.clone();
            let target = mailbox_core::EmailAddress {
                address: address.to_owned(),
                display_name: sender.then(|| reading.mail.sender.clone()),
            };
            let writable = self
                .mail_write_reason(std::slice::from_ref(&reading.mail))
                .is_none();
            items.push(
                MenuItem::action(ActionId::SaveContact, self.i18n, move |this, w, cx| {
                    let account = owner.clone();
                    let address = target.clone();
                    this.join(
                        this.service.blocking(move || {
                            let account = account
                                .parse()
                                .map_err(|error: uuid::Error| error.to_string())?;
                            mailbox_service::contacts::contact_add_address(account, address)
                        }),
                        w,
                        cx,
                        |this, result, _, cx| {
                            let message = result.err().unwrap_or_else(|| {
                                tr(this.i18n, "已保存联系人", "Contact saved").to_owned()
                            });
                            this.report(message, cx);
                        },
                    );
                })
                .disabled_if(
                    !writable,
                    tr(self.i18n, "联系人不可写入", "Contacts are read-only"),
                ),
            );
        }
        Menu {
            title: address.to_owned(),
            items,
        }
    }

    pub(super) fn attachment_context_trigger(
        row: Stateful<Div>,
        index: usize,
        name: &str,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let title = name.to_owned();
        #[cfg(feature = "ui-harness")]
        let row = row.child(
            gpui_kit::canvas(
                |_, _, _| (),
                |bounds, (), _, _| {
                    crate::harness::record_polish_target("reader-attachment".to_owned(), bounds);
                },
            )
            .absolute()
            .inset_0(),
        );
        context_menu::trigger(
            row,
            move |this, _, _| Menu {
                title: title.clone(),
                items: vec![
                    MenuItem::action(ActionId::OpenAttachment, this.i18n, move |this, w, cx| {
                        this.open_attachment(index, w, cx);
                    })
                    .disabled_if(
                        !mailbox_service::sync_commands::attachment::attachment_can_open(&title),
                        tr(
                            this.i18n,
                            "请先保存此类型的附件",
                            "Save this file type before opening",
                        ),
                    ),
                    MenuItem::action(ActionId::SaveAttachmentAs, this.i18n, move |this, w, cx| {
                        this.save_attachment_as(index, w, cx);
                    }),
                    MenuItem::action(ActionId::SaveAttachment, this.i18n, move |this, w, cx| {
                        this.save_attachment(index, w, cx);
                    }),
                ],
            },
            cx,
        )
    }
}

fn link_address(link: &Link) -> Option<String> {
    match link {
        Link::External(url) => Some(url.to_string()),
        Link::Anchor(target) => Some(format!("#{target}")),
        Link::Mailto(target) => {
            let mut url = url::Url::parse(&format!("mailto:{}", target.to.join(","))).ok()?;
            let pairs = [
                ("cc", target.cc.join(",")),
                ("bcc", target.bcc.join(",")),
                ("subject", target.subject.clone()),
                ("body", target.body.clone()),
            ];
            for (name, value) in pairs.into_iter().filter(|(_, value)| !value.is_empty()) {
                url.query_pairs_mut().append_pair(name, &value);
            }
            Some(url.into())
        }
    }
}
