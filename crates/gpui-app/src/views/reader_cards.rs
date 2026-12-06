//! 邮件安全、摘要、附件和邀请卡片。
use super::{
    icons::{IconName, icon},
    reader::Reading,
    reader_tools::AttachmentState,
    shell::Shell,
    tr, ui,
};
use crate::{
    i18n::I18n,
    theme::{FONT_SIZES, SPACING},
};
use gpui_kit::{
    Context, Div, ParentElement, StatefulInteractiveElement, Styled, div,
    prelude::FluentBuilder as _, px, rgb,
};

impl Shell {
    #[allow(clippy::too_many_lines, reason = "同一视图的层级与交互按阅读顺序声明")]
    pub(super) fn reader_cards(&self, reading: &Reading, cx: &Context<Self>) -> Div {
        let mut cards = div()
            .flex()
            .flex_col()
            .gap(px(SPACING[0]))
            .px(px(SPACING[5]));
        let cached = reading
            .summary
            .as_ref()
            .filter(|summary| !summary.summary.trim().is_empty())
            .map(|summary| &summary.summary);
        if self
            .state
            .config
            .as_ref()
            .is_some_and(|config| config.ai_enabled)
            || cached.is_some()
            || reading.manual_summary.is_some()
        {
            let running = reading.ai_job.is_some();
            let label = if running {
                tr(self.i18n, "取消摘要任务", "Cancel summary")
            } else if cached.is_some() || reading.manual_summary.is_some() {
                tr(self.i18n, "重试摘要", "Regenerate summary")
            } else {
                tr(self.i18n, "生成摘要", "Generate summary")
            };
            let summary = reading.manual_summary.as_ref().or(cached);
            let t = self.theme;
            cards = cards.child(
                div()
                    .bg(rgb(t.surface_raised))
                    .border_1()
                    .border_color(rgb(t.border_soft))
                    .rounded(px(6.))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .min_w_0()
                            .items_center()
                            .px(px(4.))
                            .gap(px(4.))
                            .child(Self::on_control(
                                ui::nav_row(
                                    "summary-toggle",
                                    tr(self.i18n, "AI 摘要", "AI summary"),
                                    IconName::Sparkles,
                                    None,
                                    false,
                                    t,
                                )
                                .flex_1()
                                .aria_expanded(reading.controls.summary_open)
                                .child(icon(
                                    if reading.controls.summary_open {
                                        IconName::ChevronUp
                                    } else {
                                        IconName::ChevronDown
                                    },
                                    14.,
                                    t.muted,
                                )),
                                |this, _, cx| {
                                    if let Some(reading) = &mut this.reading {
                                        reading.controls.summary_open =
                                            !reading.controls.summary_open;
                                    }
                                    cx.notify();
                                },
                                cx,
                            ))
                            .when(
                                self.writable()
                                    && (reading.controls.summary_open
                                        || summary.is_none()
                                        || running),
                                |row| {
                                    row.child(
                                        self.button(
                                            "summary",
                                            label,
                                            false,
                                            |this, w, cx| {
                                                if let Some(reading) = &mut this.reading {
                                                    reading.controls.summary_open = true;
                                                }
                                                this.summary_action(w, cx);
                                            },
                                            cx,
                                        )
                                        .h(px(24.)),
                                    )
                                },
                            )
                            .when(
                                !reading.controls.summary_open && summary.is_some() && !running,
                                |row| {
                                    row.child(ui::badge(
                                        self.i18n.text("native.ui.summaryAvailable"),
                                        t.muted,
                                        t,
                                    ))
                                },
                            ),
                    )
                    .when(reading.controls.summary_open, |row| {
                        row.when_some(summary, |row, body| {
                            row.child(
                                div()
                                    .p(px(SPACING[2]))
                                    .text_size(px(FONT_SIZES[2]))
                                    .child(body.clone()),
                            )
                        })
                    }),
            );
        }
        if !reading.attachments.is_empty() {
            cards = cards.child(
                div().flex().flex_wrap().gap(px(SPACING[0])).children(
                    reading
                        .attachments
                        .iter()
                        .enumerate()
                        .map(|(index, attachment)| {
                            let status = match &attachment.state {
                                AttachmentState::Ready => tr(self.i18n, "保存", "Save"),
                                AttachmentState::Saving(_) => {
                                    tr(self.i18n, "保存中 · 取消", "Saving · Cancel")
                                }
                                AttachmentState::Saved(_) => tr(self.i18n, "已保存", "Saved"),
                                AttachmentState::Failed(_) => {
                                    tr(self.i18n, "失败 · 重试", "Failed · Retry")
                                }
                            };
                            let size = attachment_size(self.i18n, attachment.bytes);
                            let text = format!("{} · {size} · {status}", attachment.name);
                            Self::attachment_context_trigger(
                                self.button(
                                    ("reader-attachment", index),
                                    text,
                                    false,
                                    move |this, window, cx| this.save_attachment(index, window, cx),
                                    cx,
                                ),
                                index,
                                &attachment.name,
                                cx,
                            )
                        }),
                ),
            );
        }
        if let Some(invite) = &reading.invite {
            let mut row = div()
                .flex()
                .flex_wrap()
                .gap(px(SPACING[2]))
                .child(invite.title.clone());
            if self.writable() {
                for (key, zh, en) in [
                    ("accepted", "接受", "Accept"),
                    ("tentative", "暂定", "Tentative"),
                    ("declined", "拒绝", "Decline"),
                ] {
                    row = row.child(self.button(
                        key,
                        tr(self.i18n, zh, en),
                        false,
                        move |this, w, cx| this.respond_invite(key, w, cx),
                        cx,
                    ));
                }
            }
            cards = cards.child(row);
        }
        cards
    }
}

fn attachment_size(i18n: I18n, bytes: u64) -> String {
    let (unit, divisor) = match bytes {
        0..1024 => return format!("{bytes} {}", i18n.text("native.reader.attachmentBytes")),
        1024..1_048_576 => ("native.reader.attachmentKilobytes", 1024),
        _ => ("native.reader.attachmentMegabytes", 1_048_576),
    };
    let whole = bytes / divisor;
    let tenths = ((bytes % divisor) * 10 + divisor / 2) / divisor;
    let (whole, tenth) = (whole + tenths / 10, tenths % 10);
    let value = if tenth == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{tenth}")
    };
    format!("{value} {}", i18n.text(unit))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Locale;

    #[test]
    fn attachment_size_uses_readable_localized_units() {
        let zh = I18n::new(Locale::ZhCn);
        let en = I18n::new(Locale::EnUs);
        assert_eq!(attachment_size(zh, 16), "16 字节");
        assert_eq!(attachment_size(en, 16), "16 B");
        assert_eq!(attachment_size(zh, 347_152), "339 KB");
        assert_eq!(attachment_size(en, 1_570_000), "1.5 MB");
    }
}
