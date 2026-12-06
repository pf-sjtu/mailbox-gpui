//! 核对目标域名、逐组确认与系统打开回执。
use super::{Link, SettingsView, TaskKind, column};
use crate::views::ui::confirmation;
use gpui_kit::{
    Context, Div, InteractiveElement, ParentElement, Role, StatefulInteractiveElement, Window, div,
};
use mailbox_service::{
    dtos::OpenExternalUrlRequestDto,
    system::{app_lock_status, open_external_url},
};

impl SettingsView {
    pub(super) fn confirm_unsubscribe(
        &mut self,
        mut links: Vec<Link>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if links.is_empty() || self.service.observe_only() || self.busy("unsub-open") {
            return;
        }
        links.sort_by(|left, right| left.domain.cmp(&right.domain));
        let mut focus = confirmation::FocusCycle::new(cx.focus_handle(), cx.focus_handle());
        focus.remember(w, cx);
        focus.cancel.focus(w, cx);
        self.form.unsubscribe.confirm_focus = Some(focus);
        self.form.unsubscribe.confirmation = links;
    }

    fn close_unsubscribe_confirmation(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.form.unsubscribe.confirmation.clear();
        if let Some(mut focus) = self.form.unsubscribe.confirm_focus.take() {
            focus.restore(&self.page_scroll_focus, w, cx);
        }
    }

    pub(super) fn unsubscribe_confirmation(&self, cx: &Context<Self>) -> Div {
        let items = &self.form.unsubscribe.confirmation;
        let Some((first, focus)) = items
            .first()
            .zip(self.form.unsubscribe.confirm_focus.as_ref())
        else {
            return div();
        };
        let count = domain_count(items);
        let theme = self.snapshot.theme;
        let card = column()
            .id("unsub-domain-confirmation")
            .role(Role::Dialog)
            .aria_label(self.snapshot.i18n.text("native.b3.reviewUnsubscribeLinks"))
            .on_key_down(cx.listener(|this, event: &gpui_kit::KeyDownEvent, w, cx| {
                if event.keystroke.key == "escape" {
                    this.close_unsubscribe_confirmation(w, cx);
                    cx.stop_propagation();
                }
            }))
            .child(self.hint(format!(
                "{} · {} · {} {count}",
                self.snapshot.i18n.text("native.b3.confirmDestinationDomain"),
                first.domain,
                self.snapshot.i18n.text("native.b3.links")
            )))
            .child(
                self.hint(
                    self.snapshot
                        .i18n
                        .text("native.b3.theSystemOpensTheLinksTheDestinationSite"),
                ),
            )
            .children((items.len() > count).then(|| {
                self.hint(format!(
                    "{} · {}",
                    self.snapshot
                        .i18n
                        .text("native.b3.otherLinksWillBeReviewedByDomain"),
                    items.len() - count
                ))
            }))
            .child(
                confirmation::footer(theme)
                    .child(
                        self.button(
                            "unsub-cancel-confirm",
                            self.local("取消", "Cancel"),
                            false,
                            Self::close_unsubscribe_confirmation,
                            cx,
                        )
                        .track_focus(&focus.cancel),
                    )
                    .child(
                        Self::on_control(
                            confirmation::submit(
                                "unsub-confirm",
                                self.local("确认打开", "Confirm and open"),
                                true,
                                theme,
                            ),
                            Self::open_unsubscribe_links,
                            cx,
                        )
                        .track_focus(&focus.submit),
                    ),
            );
        div().child(confirmation::tab_scope(
            card,
            vec![focus.cancel.clone(), focus.submit.clone()],
        ))
    }

    fn open_unsubscribe_links(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy("unsub-open") || self.service.observe_only() {
            return;
        }
        let count = domain_count(&self.form.unsubscribe.confirmation);
        if count == 0 {
            return;
        }
        let items: Vec<_> = self.form.unsubscribe.confirmation.drain(..count).collect();
        if let Some(focus) = &self.form.unsubscribe.confirm_focus {
            focus.cancel.focus(w, cx);
        }
        if self.form.unsubscribe.confirmation.is_empty() {
            self.close_unsubscribe_confirmation(w, cx);
        }
        self.blocking(
            "unsub-open",
            TaskKind::Action,
            move || {
                Ok(items
                    .into_iter()
                    .map(|link| {
                        let opened = app_lock_status().is_ok_and(|status| !status.locked)
                            && open_external_url(OpenExternalUrlRequestDto { url: link.url })
                                .is_ok();
                        (link.domain, opened)
                    })
                    .collect::<Vec<_>>())
            },
            w,
            cx,
            |this, receipts, _, _| this.form.unsubscribe.receipts.extend(receipts),
        );
    }
}

fn domain_count(items: &[Link]) -> usize {
    items.first().map_or(0, |first| {
        items
            .iter()
            .take_while(|link| first.domain == link.domain)
            .count()
    })
}

#[cfg(test)]
mod tests {
    use super::{Link, domain_count};

    #[test]
    fn confirmation_processes_one_destination_domain_at_a_time() {
        let links = ["a.example.test", "a.example.test", "b.example.test"].map(|domain| Link {
            key: domain.to_owned(),
            domain: domain.to_owned(),
            url: format!("https://{domain}/unsubscribe"),
        });
        assert_eq!(domain_count(&links), 2);
        assert_eq!(domain_count(&links[2..]), 1);
        assert_eq!(domain_count(&[]), 0);
    }
}
