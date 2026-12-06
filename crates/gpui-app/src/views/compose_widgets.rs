//! 撰写表单与收起状态。
use super::{
    Pane,
    compose::{ComposeMode, Next},
    icons::IconName,
    overlays::Overlay,
    shell::{Shell, panel_head},
    tr, ui,
};
use crate::theme::SPACING;
use crate::views::ui::context_menu::{Menu, MenuItem, dropdown};
use gpui_kit::{
    AnyElement, Context, Div, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
    Window,
    component::input::{Input, Textarea},
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};

const FORMATS: [(&str, &str, IconName, &str, &str); 4] = [
    ("bold", "native.ui.bold", IconName::Bold, "**", "**"),
    ("italic", "native.ui.italic", IconName::Italic, "_", "_"),
    ("list", "native.ui.bullets", IconName::List, "\n- ", ""),
    ("quote", "native.ui.quote", IconName::Quote, "\n> ", ""),
];

impl Shell {
    #[allow(clippy::too_many_lines, reason = "同一视图的层级与交互按阅读顺序声明")]
    pub(super) fn compose_view(&self, height: f32, cx: &mut Context<Self>) -> AnyElement {
        let c = &self.composer;
        let disabled = c.saving || c.sending;
        let short = height < ui::COMPACT_HEIGHT;
        let gap = if short { SPACING[1] } else { SPACING[2] };
        let has_recipient = c.has_recipient(cx);
        let mut fields = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(gap))
            .p(px(if short { SPACING[2] } else { SPACING[4] }));
        for (zh, en, field) in [
            ("收件人", "To", &c.to),
            ("抄送", "Cc", &c.cc),
            ("密送", "Bcc", &c.bcc),
            ("主题", "Subject", &c.subject),
        ] {
            let copy = field == &c.cc || field == &c.bcc;
            if copy && short && !c.show_copy_fields {
                continue;
            }
            let is_to = field == &c.to;
            let label = tr(self.i18n, zh, en);
            let input = Input::new(field).disabled(disabled).aria_label(label);
            let label = div().child(label);
            #[cfg(feature = "ui-harness")]
            let (label, input) = if is_to {
                (
                    crate::harness::control_target("compose-to-label", label),
                    crate::harness::control_target("compose-to-input", input),
                )
            } else if field == &c.subject {
                (
                    label,
                    crate::harness::control_target("compose-subject", input),
                )
            } else {
                (label, div().child(input))
            };
            let copy_toggle = (short && is_to).then(|| {
                let count = [&c.cc, &c.bcc]
                    .into_iter()
                    .filter(|input| !input.read(cx).value().trim().is_empty())
                    .count();
                let label = self.i18n.text("native.ui.copyFieldsShort");
                let hint = self.i18n.text(if c.show_copy_fields {
                    "native.ui.hideCopyRecipients"
                } else {
                    "native.ui.showCopyRecipients"
                });

                let button = Self::on_control(
                    ui::tooltip(
                        ui::secondary(
                            "compose-copy-fields",
                            if count == 0 {
                                label.to_owned()
                            } else {
                                format!("{label} ({count})")
                            },
                            self.theme,
                        )
                        .flex_shrink_0()
                        .h(px(ui::ICON_TARGET))
                        .aria_expanded(c.show_copy_fields),
                        hint,
                    ),
                    |this, _, cx| {
                        this.composer.show_copy_fields = !this.composer.show_copy_fields;
                        cx.notify();
                    },
                    cx,
                );
                #[cfg(feature = "ui-harness")]
                let button = crate::harness::control_target("compose-copy-fields", button);
                button.into_any_element()
            });
            let feedback = is_to.then(|| {
                div()
                    .min_h(px(16.))
                    .when(!has_recipient, |slot| {
                        slot.child(
                            ui::feedback::inline(
                                ui::feedback::Tone::Warn,
                                self.i18n.text("native.ui.recipientRequired"),
                                self.theme,
                            )
                            .line_height(px(16.)),
                        )
                    })
                    .into_any_element()
            });
            fields = fields.child(ui::form_row::beside(label, input, copy_toggle, feedback));
        }
        fields = fields
            .when(c.show_sender_fields || c.account.is_none(), |fields| {
                fields.child(self.compose_options(cx))
            })
            .child(self.compose_suggestions(cx));
        fields = fields
            .when(!short, |fields| fields.child(self.compose_formats(cx)))
            .child(
                div()
                    .flex_1()
                    .min_h(px(if short { 92. } else { 180. }))
                    .child(
                        Textarea::new(&c.body)
                            .h(gpui_kit::relative(1.))
                            .disabled(disabled)
                            .aria_label(tr(self.i18n, "正文", "Message body")),
                    ),
            )
            .when(!c.quoted.is_empty(), |fields| {
                fields.child(self.button(
                    "include-quote",
                    if c.include_quote {
                        tr(self.i18n, "包含引用", "Quote included")
                    } else {
                        tr(self.i18n, "包含引用", "Include quote")
                    },
                    false,
                    |this, w, cx| {
                        this.composer.include_quote = !this.composer.include_quote;
                        this.compose_changed(w, cx);
                    },
                    cx,
                ))
            })
            .when_some(c.notice.as_ref(), |fields, notice| {
                fields.child(
                    div()
                        .text_color(rgb(self.theme.muted))
                        .child(notice.clone()),
                )
            })
            .when(!short || c.pick.is_some(), |fields| {
                fields.child(self.compose_attachments(cx))
            })
            .when(short && c.pick.is_none(), |fields| {
                fields.children(c.pick_status.clone())
            })
            .child(self.compose_ai_preview(cx));
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(rgb(self.theme.surface))
            .child(
                panel_head(self.theme)
                    .justify_between()
                    .gap(px(SPACING[1]))
                    .child(div().min_w_0().truncate().child(tr(
                        self.i18n,
                        "撰写邮件",
                        "Compose message",
                    )))
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .gap(px(SPACING[1]))
                            .when(short, |row| row.child(self.compose_format_menu(cx)))
                            .child(self.compose_sender_control(cx))
                            .child(self.icon_button(
                                "compose-focus",
                                self.i18n.text("native.ui.focusCompose"),
                                if c.is_focused() {
                                    IconName::Minimize2
                                } else {
                                    IconName::Maximize2
                                },
                                |this, _, cx| {
                                    this.composer.mode = if this.composer.is_focused() {
                                        ComposeMode::Inline
                                    } else {
                                        ComposeMode::Focus
                                    };
                                    cx.notify();
                                },
                                cx,
                            ))
                            .child(self.icon_button(
                                "compose-minimize",
                                self.i18n.text("native.ui.minimizeCompose"),
                                IconName::Minus,
                                |this, _, cx| {
                                    this.composer.mode = ComposeMode::Minimized;
                                    this.layout.narrow = Pane::List;
                                    cx.notify();
                                },
                                cx,
                            ))
                            .child(self.icon_button(
                                "compose-close",
                                self.i18n.text("native.ui.closeCompose"),
                                IconName::X,
                                |this, w, cx| {
                                    if this.composer.protected(cx) {
                                        this.composer.next = Some(Next::Close);
                                        this.show_overlay(Overlay::SwitchDraft, w, cx);
                                    } else {
                                        this.clear_composer(w, cx);
                                    }
                                },
                                cx,
                            )),
                    ),
            )
            .child(
                ui::scroll::viewport(
                    "composer-fields",
                    self.i18n.text("native.folder.detailsScroll"),
                    &c.fields_focus,
                    &c.fields_scroll,
                    fields,
                    self.theme,
                )
                .flex_1(),
            )
            .child(self.compose_footer(short, cx))
            .into_any_element()
    }

    fn compose_sender_control(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let c = &self.composer;
        let account = self
            .state
            .accounts
            .iter()
            .find(|a| Some(&a.account_id) == c.account.as_ref());
        let identity = c
            .identities
            .iter()
            .find(|identity| Some(&identity.identity_id) == c.identity.as_ref())
            .map(|identity| identity.display_name.trim())
            .filter(|name| !name.is_empty());
        let hint = self.i18n.text("native.ui.senderSettings");
        let name = identity
            .or_else(|| {
                account.map(|a| {
                    let name = a.display_name.trim();
                    if name.is_empty() {
                        a.email.split('@').next().unwrap_or(&a.email)
                    } else {
                        name
                    }
                })
            })
            .unwrap_or_else(|| self.i18n.text("native.ui.sendFrom"));
        let label = account.map_or_else(
            || hint.to_owned(),
            |a| format!("{hint} · {name} · {}", a.email),
        );
        let button = Self::on_control(
            ui::tooltip(
                ui::secondary_labeled_icon(
                    "compose-sender-fields",
                    name.to_owned(),
                    IconName::AtSign,
                    self.theme,
                )
                .max_w(px(126.))
                .h(px(ui::ICON_TARGET))
                .aria_expanded(c.show_sender_fields),
                label,
            ),
            |this, _, cx| {
                this.composer.show_sender_fields = !this.composer.show_sender_fields;
                cx.notify();
            },
            cx,
        );
        #[cfg(feature = "ui-harness")]
        let button = crate::harness::control_target("compose-sender-fields", button);
        button
    }

    fn compose_formats(&self, cx: &Context<Self>) -> Div {
        let mut formats = div().flex().flex_wrap().gap(px(SPACING[1]));
        for (id, label, icon, prefix, suffix) in FORMATS {
            formats = formats.child(self.icon_button(
                id,
                self.i18n.text(label),
                icon,
                move |this, window, cx| {
                    this.apply_compose_format(prefix, suffix, window, cx);
                },
                cx,
            ));
        }
        formats
    }

    fn compose_format_menu(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let session = self.composer.session;
        let i18n = self.i18n;
        let label = i18n.text("native.ui.composeFormatting");
        let items = FORMATS
            .into_iter()
            .map(|(_, key, icon, prefix, suffix)| {
                MenuItem::new(i18n.text(key), move |this, window, cx| {
                    if this.composer.session == session {
                        this.apply_compose_format(prefix, suffix, window, cx);
                    }
                })
                .icon(icon)
            })
            .collect();
        dropdown(
            "compose-format-anchor",
            ui::secondary_icon("compose-format-menu", label, IconName::Type, self.theme),
            Menu {
                title: label.into(),
                items,
            },
            cx.weak_entity(),
        )
    }

    fn apply_compose_format(
        &mut self,
        prefix: &str,
        suffix: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.composer.saving || self.composer.sending {
            return;
        }
        self.composer.body.update(cx, |body, cx| {
            let start = body.selected_range().start;
            let selected = body.selected_value();
            body.replace(format!("{prefix}{selected}{suffix}"), window, cx);
            if selected.is_empty() && !suffix.is_empty() {
                let caret = start + prefix.len();
                body.set_selected_range(caret..caret, cx);
            }
        });
        self.compose_changed(window, cx);
    }

    pub(super) fn compose_capsule(&self, cx: &Context<Self>) -> Div {
        let label = self.composer.subject.read(cx).value();
        panel_head(self.theme).child(self.button(
            "draft-capsule",
            if label.is_empty() {
                tr(self.i18n, "恢复撰写", "Resume draft").into()
            } else {
                label
            },
            true,
            |this, _, cx| this.restore_editor(cx),
            cx,
        ))
    }
}
