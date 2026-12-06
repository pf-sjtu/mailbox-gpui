//! 远图按钮与单封或会话内发件人授权。

use super::{
    icons::{IconName, icon},
    reader::Reading,
    shell::Shell,
    tr, ui,
};
use crate::{html_view::remote, theme::SPACING};
use gpui_kit::{
    Context, Div, InteractiveElement, ParentElement, Styled, Window, div,
    prelude::FluentBuilder as _, px, rgb,
};
use std::sync::atomic::Ordering;

impl Shell {
    #[allow(
        clippy::too_many_lines,
        reason = "安全提示和授权按钮按单行布局顺序声明"
    )]
    pub(super) fn remote_controls(
        &self,
        reading: &Reading,
        width: f32,
        short: bool,
        cx: &Context<Self>,
    ) -> Div {
        let t = self.theme;
        let remote = reading.doc.blocked_remote_images();
        let blocked = remote.saturating_sub(reading.remote_images.len());
        let mut notices = Vec::new();
        if blocked > 0 {
            notices.push(
                self.i18n
                    .text("native.reader.remoteBlockedCount")
                    .replace("{count}", &blocked.to_string()),
            );
        }
        if let Some(scan) = &reading.security {
            if scan.tracking_pixel_count > 0 {
                notices.push(
                    self.i18n
                        .text("native.ui.trackingCount")
                        .replace("{count}", &scan.tracking_pixel_count.to_string()),
                );
            }
            if !scan.suspicious_links.is_empty() {
                notices.push(
                    self.i18n
                        .text("native.ui.suspiciousCount")
                        .replace("{count}", &scan.suspicious_links.len().to_string()),
                );
            }
            if scan.has_phishing_risk {
                notices.push(self.i18n.text("native.ui.securityWarning").to_owned());
            }
        }
        let key = (
            reading.mail.account_id.clone(),
            reading.mail.from_address.trim().to_ascii_lowercase(),
        );
        let trusted = self.trusted_senders.contains(&key);
        if notices.is_empty() && !trusted && !reading.loading_remote {
            return div();
        }
        let text = if reading.loading_remote {
            tr(self.i18n, "正在加载已授权的图片", "Loading approved images").to_owned()
        } else if notices.is_empty() {
            self.i18n.text("native.ui.imagesLoaded").to_owned()
        } else {
            notices.join(" · ")
        };
        let authorization = |id, label, name| {
            if width < 600. {
                ui::ghost_icon(id, label, name, t).size(px(24.))
            } else {
                ui::secondary_labeled_icon(id, label, name, t)
                    .h(px(24.))
                    .text_size(px(12.))
                    .flex_shrink_0()
            }
        };
        let row = div()
            .flex()
            .h(px(if short { 24. } else { 32. }))
            .min_w_0()
            .items_center()
            .gap(px(SPACING[1]))
            .px(px(SPACING[1]))
            .rounded(px(6.))
            .bg(rgb(t.secondary))
            .text_color(rgb(t.warning))
            .child(icon(IconName::ShieldAlert, 14., t.warning))
            .child(ui::tooltip(
                div()
                    .id("reader-security")
                    .flex_1()
                    .min_w_0()
                    .text_size(px(12.))
                    .truncate()
                    .child(text.clone()),
                text,
            ))
            .when(!reading.loading_remote && blocked > 0, |row| {
                row.child(Self::on_control(
                    authorization(
                        "allow-images",
                        self.i18n.text("native.ui.remoteForMessage"),
                        IconName::ImageDown,
                    ),
                    |this, w, cx| this.fetch_remote(false, w, cx),
                    cx,
                ))
            })
            .when(
                !reading.loading_remote && remote > 0 && !key.1.is_empty(),
                |row| {
                    row.child(Self::on_control(
                        authorization(
                            "trust-sender-images",
                            self.i18n.text(if trusted {
                                "native.ui.removeImageTrust"
                            } else {
                                "native.ui.remoteForSession"
                            }),
                            if trusted {
                                IconName::ShieldOff
                            } else {
                                IconName::ShieldCheck
                            },
                        ),
                        move |this, w, cx| {
                            if this.trusted_senders.remove(&key) {
                                if let Some(reading) = this.reading.as_mut() {
                                    for image in
                                        reading.remote_images.drain().map(|(_, image)| image)
                                    {
                                        image.remove_asset(cx);
                                    }
                                }
                                cx.notify();
                            } else {
                                this.fetch_remote(true, w, cx);
                            }
                        },
                        cx,
                    ))
                },
            );
        div()
            .px(px(ui::READER_INSET))
            .pb(px(if short { 0. } else { SPACING[1] }))
            .child(row)
    }

    pub(super) fn load_trusted_images(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.reading.as_ref().is_some_and(|reading| {
            self.trusted_senders.contains(&(
                reading.mail.account_id.clone(),
                reading.mail.from_address.trim().to_ascii_lowercase(),
            ))
        }) {
            self.fetch_remote(false, window, cx);
        }
    }

    fn fetch_remote(&mut self, trust: bool, window: &Window, cx: &mut Context<Self>) {
        if self.locked {
            return;
        }
        if let Err(error) = mailbox_service::network_policy::require_network_access() {
            self.report(error.to_string(), cx);
            return;
        }
        let Some(reading) = &mut self.reading else {
            return;
        };
        if reading.loading_remote {
            return;
        }
        let urls = remote::urls(&reading.doc);
        if urls.is_empty() {
            return;
        }
        if trust {
            self.trusted_senders.insert((
                reading.mail.account_id.clone(),
                reading.mail.from_address.trim().to_ascii_lowercase(),
            ));
        }
        reading.loading_remote = true;
        let generation = self.reader_generation.current();
        let signal = self.remote_epoch.clone();
        let epoch = signal.load(Ordering::Acquire);
        self.task(
            remote::fetch(urls, signal, epoch),
            window,
            cx,
            move |this, result, _, cx| {
                if !this.reader_generation.accepts(generation) {
                    return;
                }
                if let Some(reading) = &mut this.reading {
                    reading.loading_remote = false;
                }
                let images = match result {
                    Ok(images) => images,
                    Err(error) => return this.report(error, cx),
                };
                let failed = images.is_empty();
                if let Some(reading) = &mut this.reading {
                    reading.remote_images = images;
                }
                if failed {
                    this.report(
                        tr(
                            this.i18n,
                            "没有可加载的受支持远图",
                            "No supported remote images loaded",
                        )
                        .to_owned(),
                        cx,
                    );
                }
                cx.notify();
            },
        );
        cx.notify();
    }
}
