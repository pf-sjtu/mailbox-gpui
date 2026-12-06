//! 阅读器固定命令栏和原生正文。
use super::{
    icons::{IconName, icon},
    overlays::Overlay,
    reader::Reading,
    shell::Shell,
    ui,
};
use crate::{
    html_view::{Link, render::ReaderOptions},
    theme::{FONT_SIZES, SPACING},
};
use gpui_kit::{
    AnyElement, Context, Div, Focusable, FontWeight, InteractiveElement, IntoElement,
    ParentElement, StatefulInteractiveElement, Styled,
    component::input::{Input, InputEvent},
    div,
    prelude::FluentBuilder as _,
    px, relative, rgb,
};

impl Shell {
    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_reader_at_tail(&self) -> bool {
        self.reading
            .as_ref()
            .is_some_and(|reading| reading.view.harness_at_tail())
    }

    pub(super) fn handle_find_enter(&self, event: &InputEvent, cx: &mut Context<Self>) {
        if let InputEvent::PressEnter {
            secondary: false,
            shift,
        } = event
            && let Some(reading) = &self.reading
        {
            reading.view.step_match(*shift);
            cx.notify();
        }
    }

    #[allow(clippy::too_many_lines, reason = "同一视图的层级与交互按阅读顺序声明")]
    pub(super) fn reader_or_compose(
        &self,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.composer.is_visible() {
            return self.compose_view(height, cx);
        }
        if self.query.scope == crate::state::MailScope::Outbox {
            return self.outbox_detail(cx).into_any_element();
        }
        let panel = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(rgb(self.theme.surface));
        let Some(reading) = self.reading.as_ref() else {
            return panel
                .justify_center()
                .child(ui::empty_state(
                    IconName::MailOpen,
                    self.i18n.text("native.reader.whatNext"),
                    "",
                    self.theme,
                ))
                .into_any_element();
        };
        let short = height <= 600.;
        let column_width = width.min(ui::READER_TEXT_WIDTH + 2. * ui::READER_INSET);
        let mail = &reading.mail;
        let t = self.theme;
        let date = mail
            .date
            .and_then(|epoch| chrono::DateTime::from_timestamp(epoch, 0))
            .map(|utc| {
                let local = utc.with_timezone(&chrono::Local);
                self.i18n.date_time(local.date_naive(), local.time())
            })
            .unwrap_or_default();
        let subject = if mail.subject.is_empty() {
            self.i18n.text("mail.noSubject").to_owned()
        } else {
            mail.subject.clone()
        };
        let subject_line = div()
            .id("reader-subject")
            .min_w_0()
            .text_size(px(if short { FONT_SIZES[4] } else { 18. }))
            .font_weight(FontWeight::SEMIBOLD)
            .when(short, |el| el.line_height(px(18.)).truncate())
            .child(self.selectable_header("subject", subject.clone()));
        let header = div()
            .w_full()
            .max_w(px(column_width))
            .self_center()
            .px(px(ui::READER_INSET))
            .pt(px(if short { SPACING[0] } else { SPACING[4] }))
            .pb(px(if short { 0. } else { SPACING[2] }))
            .flex()
            .flex_col()
            .gap(px(if short { 0. } else { SPACING[2] }))
            .flex_shrink_0()
            .child(ui::tooltip(subject_line, subject))
            .when(short, |el| {
                let label = self.i18n.text("native.reader.details");
                let date = date.clone();
                let details = self
                    .icon_button(
                        "reader-details",
                        label,
                        IconName::ChevronDown,
                        |this, _, cx| {
                            if let Some(reading) = this.reading.as_mut() {
                                reading.details_open = !reading.details_open;
                                cx.notify();
                            }
                        },
                        cx,
                    )
                    .size(px(20.))
                    .aria_expanded(reading.details_open);
                #[cfg(feature = "ui-harness")]
                let details = crate::harness::control_target("reader-details", details);
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(SPACING[1]))
                        .child(Self::sender_context_trigger(
                            div()
                                .id("reader-sender-compact")
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(FONT_SIZES[1]))
                                .child(
                                    self.selectable_header("compact-sender", mail.sender.clone()),
                                ),
                            &mail.from_address,
                            cx,
                        ))
                        .when(!reading.attachments.is_empty(), |row| {
                            let attachment_jump = self
                                .icon_button(
                                    "reader-attachments",
                                    self.i18n
                                        .text("native.reader.jumpAttachments")
                                        .replace("{count}", &reading.attachments.len().to_string()),
                                    IconName::Paperclip,
                                    |this, window, cx| {
                                        if let Some(reading) = &this.reading {
                                            reading.view.scroll_to_tail();
                                            this.reader_body_focus.focus(window, cx);
                                            cx.notify();
                                        }
                                    },
                                    cx,
                                )
                                .size(px(20.));
                            #[cfg(feature = "ui-harness")]
                            let attachment_jump = crate::harness::control_target(
                                "reader-attachments",
                                attachment_jump,
                            );
                            row.child(attachment_jump)
                        })
                        .child(details),
                )
                .when(reading.details_open, |header| {
                    header.child(
                        div()
                            .flex()
                            .flex_col()
                            .text_size(px(FONT_SIZES[1]))
                            .text_color(rgb(t.muted))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(SPACING[2]))
                                    .child(Self::sender_context_trigger(
                                        div()
                                            .id("reader-address-compact")
                                            .min_w_0()
                                            .truncate()
                                            .child(self.selectable_header(
                                                "compact-address",
                                                mail.from_address.clone(),
                                            )),
                                        &mail.from_address,
                                        cx,
                                    ))
                                    .child(self.selectable_header("compact-date", date)),
                            )
                            .when_some(reading.headers.as_ref(), |details, headers| {
                                details.when(!headers.to.is_empty(), |details| {
                                    details.child(self.reader_recipients(&headers.to, cx))
                                })
                            }),
                    )
                })
            })
            .when(!short, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(SPACING[2]))
                        .min_w_0()
                        .child(ui::avatar(&mail.sender, 32., t))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(Self::sender_context_trigger(
                                    div()
                                        .id("reader-sender-wide")
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .min_w_0()
                                        .child(
                                            div()
                                                .truncate()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(self.selectable_header(
                                                    "sender",
                                                    mail.sender.clone(),
                                                )),
                                        )
                                        .when(mail.sender != mail.from_address, |row| {
                                            row.child(
                                                div()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(px(FONT_SIZES[1]))
                                                    .text_color(rgb(t.muted))
                                                    .child(self.selectable_header(
                                                        "address",
                                                        mail.from_address.clone(),
                                                    )),
                                            )
                                        }),
                                    &mail.from_address,
                                    cx,
                                ))
                                .when_some(
                                    reading
                                        .headers
                                        .as_ref()
                                        .filter(|headers| !headers.to.is_empty()),
                                    |column, headers| {
                                        column.child(self.reader_recipients(&headers.to, cx))
                                    },
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(FONT_SIZES[1]))
                                .text_color(rgb(t.muted))
                                .child(self.selectable_header("date", date)),
                        ),
                )
            })
            .when_some(reading.error.as_ref(), |header, error| {
                header.child(div().text_color(rgb(t.danger)).child(error.clone()))
            });
        let shell = cx.weak_entity();
        let context_shell = shell.clone();
        let search = self.find.read(cx).value();
        let options = ReaderOptions {
            i18n: self.i18n,
            original_light_bg: reading.controls.original_light,
            search_term: if reading.controls.find_open {
                search.as_ref()
            } else {
                ""
            },
            on_link: Some(std::rc::Rc::new(move |link, window, cx| {
                let _ = shell.update(cx, |this, cx| {
                    if this.locked {
                        return;
                    }
                    match link {
                        Link::External(_) => {
                            this.show_overlay(Overlay::Link(link.clone()), window, cx);
                        }
                        Link::Mailto(target) => this.mailto(target.clone(), window, cx),
                        Link::Anchor(_) => {}
                    }
                });
            })),
            on_link_context: Some(std::rc::Rc::new(move |link, position, window, cx| {
                let _ = context_shell.update(cx, |this, cx| {
                    let menu = this.reader_context_menu(Some(link), window, cx);
                    this.open_context_menu(menu, position, window, cx);
                });
            })),
            bitmaps: None,
            remote_images: Some(&reading.remote_images),
            remote_notice_in_header: true,
            selection_focus: Some(self.reader_body_focus.clone()),
        };
        let body = reading.view.render_with_tail(
            &reading.doc,
            t,
            &options,
            short.then(|| {
                div()
                    .w_full()
                    .max_w(px(ui::READER_TEXT_WIDTH))
                    .child(self.reader_cards(reading, cx))
                    .into_any_element()
            }),
            Some(cx),
        );
        panel
            .child(
                div()
                    .w_full()
                    .max_w(px(column_width))
                    .self_center()
                    .child(self.reader_toolbar(reading, column_width, short, cx)),
            )
            .when(reading.controls.find_open, |panel| {
                panel.child(self.find_bar(column_width, reading, short, cx))
            })
            .child(
                self.reader_header_context(
                    div()
                        .id("reader-metadata")
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .max_h(relative(if short { 0.48 } else { 0.42 }))
                        .overflow_y_scroll()
                        .child(header)
                        .child(
                            div()
                                .w_full()
                                .max_w(px(column_width))
                                .self_center()
                                .child(self.remote_controls(reading, column_width, short, cx))
                                .when(!short, |el| el.child(self.reader_cards(reading, cx))),
                        ),
                    cx,
                ),
            )
            .when_some(reading.charset_repair, |panel, status| {
                panel.child(
                    div()
                        .id("reader-charset-repair-status")
                        .w_full()
                        .max_w(px(column_width))
                        .self_center()
                        .flex_shrink_0()
                        .px(px(SPACING[2]))
                        .py(px(SPACING[1]))
                        .text_size(px(FONT_SIZES[1]))
                        .text_color(rgb(t.muted))
                        .child(self.i18n.text(status.label()).to_owned()),
                )
            })
            .child(self.reader_body_context(body, cx))
            .into_any_element()
    }
    fn find_bar(&self, width: f32, reading: &Reading, short: bool, cx: &Context<Self>) -> Div {
        let t = self.theme;
        let (index, count) = reading.view.match_status();
        let hidden = reading.view.hidden_match_count();
        let has_term = !self.find.read(cx).value().trim().is_empty();
        let step = |previous| {
            move |this: &mut Self, _: &mut gpui_kit::Window, cx: &mut Context<Self>| {
                if let Some(reading) = this.reading.as_ref() {
                    reading.view.step_match(previous);
                    cx.notify();
                }
            }
        };
        let next = self
            .icon_button(
                "find-next",
                self.i18n.text("native.ui.findNext"),
                IconName::ChevronDown,
                step(false),
                cx,
            )
            .size(px(20.));
        #[cfg(feature = "ui-harness")]
        let next = crate::harness::control_target("find-next", next);
        div()
            .w_full()
            .max_w(px(width))
            .self_center()
            .px(px(ui::READER_INSET))
            .py(px(if short { 0. } else { SPACING[0] }))
            .child(
                Input::new(&self.find)
                    .prefix(icon(IconName::Search, 14., t.muted))
                    .suffix(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(SPACING[0]))
                            .when(has_term, |row| {
                                row.child(ui::tooltip(
                                    div()
                                        .id("find-match-count")
                                        .text_color(rgb(t.muted))
                                        .text_size(px(FONT_SIZES[1]))
                                        .child(if count == 0 && hidden == 0 {
                                            self.i18n.text("native.ui.findNoMatches").to_owned()
                                        } else {
                                            self.i18n
                                                .text("native.reader.visibleMatches")
                                                .replace("{index}", &index.to_string())
                                                .replace("{count}", &count.to_string())
                                        }),
                                    self.i18n.text("native.reader.matchScope"),
                                ))
                            })
                            .when(count > 1, |row| {
                                row.child(
                                    self.icon_button(
                                        "find-previous",
                                        self.i18n.text("native.ui.findPrevious"),
                                        IconName::ChevronUp,
                                        step(true),
                                        cx,
                                    )
                                    .size(px(20.)),
                                )
                                .child(next)
                            })
                            .when(hidden > 0, |row| {
                                row.child(self.expand_find_quotes_button(hidden, cx))
                            })
                            .child(
                                self.icon_button(
                                    "close-reader-find",
                                    self.i18n.text("native.ui.closeFind"),
                                    IconName::X,
                                    Self::close_reader_find,
                                    cx,
                                )
                                .size(px(20.)),
                            ),
                    )
                    .aria_label(self.i18n.text("native.reader.search")),
            )
    }

    fn expand_find_quotes_button(
        &self,
        hidden: usize,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let label = self
            .i18n
            .text("native.reader.expandHiddenMatches")
            .replace("{count}", &hidden.to_string());
        let hint = self
            .i18n
            .text("native.reader.expandHiddenMatchesHint")
            .replace("{count}", &hidden.to_string());
        let button = Self::on_control(
            ui::tooltip(
                ui::secondary("find-expand-quotes", label, self.theme).h(px(22.)),
                hint,
            ),
            |this, window, cx| {
                if let Some(reading) = this.reading.as_ref() {
                    reading
                        .view
                        .expand_matching_quotes(&reading.doc, &this.find.read(cx).value());
                    this.find.focus_handle(cx).focus(window, cx);
                    cx.notify();
                }
            },
            cx,
        );
        #[cfg(feature = "ui-harness")]
        let button = crate::harness::control_target("find-expand-quotes", button);
        button
    }
}
