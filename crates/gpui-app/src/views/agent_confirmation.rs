use super::{shell::Shell, ui};
use crate::{
    actions::KeyContext,
    theme::{FONT_SIZES, RADII, SPACING},
};
use gpui_kit::{
    Context, Div, FocusHandle, InteractiveElement, ParentElement, ScrollHandle,
    StatefulInteractiveElement, Styled, Task, Window, div, prelude::FluentBuilder as _, px, rgb,
    rgba,
};
use mailbox_service::agent_api::{
    self, ConfirmationDecision, ConfirmationSummary, PendingConfirmation,
};
use std::time::Duration;
use uuid::Uuid;

pub(super) struct AgentConfirmationView {
    card: Option<PendingConfirmation>,
    reject_focus: FocusHandle,
    approve_focus: FocusHandle,
    save_focus: FocusHandle,
    prior_focus: Option<FocusHandle>,
    details_focus: FocusHandle,
    details_scroll: ScrollHandle,
    tick: Option<Task<()>>,
}

impl AgentConfirmationView {
    pub(super) fn new(cx: &mut Context<Shell>) -> Self {
        Self {
            card: None,
            reject_focus: cx.focus_handle(),
            approve_focus: cx.focus_handle(),
            save_focus: cx.focus_handle(),
            prior_focus: None,
            details_focus: cx.focus_handle(),
            details_scroll: ScrollHandle::new(),
            tick: None,
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.card.is_some()
    }

    pub(super) fn clear(&mut self) {
        self.card = None;
        self.prior_focus = None;
        self.tick = None;
    }
}

impl Shell {
    pub(super) fn sync_agent_confirmation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked {
            self.agent_confirmation.clear();
            return;
        }
        let pending = agent_api::pending_confirmation();
        self.show_agent_confirmation(pending, window, cx);
    }

    fn show_agent_confirmation(
        &mut self,
        pending: Option<PendingConfirmation>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = &mut self.agent_confirmation;
        let old = view.card.as_ref().map(|card| card.id);
        let new = pending.as_ref().map(|card| card.id);
        if old == new {
            return;
        }
        view.card = pending;
        view.details_scroll = ScrollHandle::new();
        if let Some(id) = new {
            if old.is_none() {
                view.prior_focus = window.focused(cx);
            }
            view.reject_focus.focus(window, cx);
            let executor = cx.background_executor().clone();
            view.tick = Some(cx.spawn_in(window, async move |weak, cx| {
                loop {
                    executor.timer(Duration::from_secs(1)).await;
                    let Ok(keep) = weak.update_in(cx, |this, window, cx| {
                        let Some(card) = this
                            .agent_confirmation
                            .card
                            .as_ref()
                            .filter(|card| card.id == id)
                        else {
                            return false;
                        };
                        if card.seconds_left() == 0 {
                            this.sync_agent_confirmation(window, cx);
                            return false;
                        }
                        cx.notify();
                        true
                    }) else {
                        break;
                    };
                    if !keep {
                        break;
                    }
                }
            }));
        } else {
            view.tick = None;
            view.prior_focus
                .take()
                .unwrap_or_else(|| self.focus.clone())
                .focus(window, cx);
        }
        cx.notify();
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn show_harness_agent_confirmation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_agent_confirmation(
            Some(PendingConfirmation {
                id: Uuid::nil(),
                deadline: std::time::Instant::now() + Duration::from_mins(5),
                summary: ConfirmationSummary::Send {
                    from: "research@example.test".into(),
                    to: vec!["reader@example.test".into()],
                    cc: vec![],
                    bcc: vec![],
                    subject: "Research update".into(),
                    body: "The updated note is attached. Please check the revised numbers.\n\n"
                        .repeat(18),
                    html: None,
                    attachments: vec![
                        "report.pdf".into(),
                        "reconciled.csv".into(),
                        "scope-notes.txt".into(),
                    ],
                },
            }),
            window,
            cx,
        );
    }

    pub(super) fn reject_agent_confirmation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.agent_confirmation.card.as_ref().map(|card| card.id) {
            self.decide_agent(id, ConfirmationDecision::Reject, window, cx);
        }
    }

    fn decide_agent(
        &mut self,
        id: Uuid,
        decision: ConfirmationDecision,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.locked
            && self
                .agent_confirmation
                .card
                .as_ref()
                .is_some_and(|card| card.id == id)
        {
            let _ = agent_api::resolve(id, decision);
            self.sync_agent_confirmation(window, cx);
        }
    }

    fn confirmation_field(&self, key: &str, value: String) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(SPACING[0]))
            .child(
                div()
                    .text_size(px(FONT_SIZES[1]))
                    .text_color(rgb(self.theme.muted))
                    .child(self.i18n.text(key).to_owned()),
            )
            .child(div().min_w_0().child(value))
    }

    #[allow(clippy::too_many_lines, reason = "原生确认卡按键位和阅读顺序声明")]
    pub(super) fn agent_confirmation_layer(
        &self,
        cx: &Context<Self>,
    ) -> Option<impl gpui_kit::IntoElement + use<>> {
        let card = self.agent_confirmation.card.as_ref()?;
        let id = card.id;
        let t = self.theme;
        let title = self.i18n.text(match card.summary {
            ConfirmationSummary::Send { .. } => "agent.confirm_send",
            ConfirmationSummary::Delete { .. } => "agent.confirm_delete",
        });
        let send = matches!(card.summary, ConfirmationSummary::Send { .. });
        let yes = self
            .i18n
            .text(if send { "agent.send" } else { "agent.delete" });
        let approve = ui::confirmation::submit("agent-approve", yes, !send, t);
        // 显式点击或辅助技术激活才可批准。键盘焦点始终先落在拒绝。
        let accessible = cx.listener(move |this, (): &(), window, cx| {
            this.decide_agent(id, ConfirmationDecision::Approve, window, cx);
        });
        let approve = approve
            .track_focus(&self.agent_confirmation.approve_focus)
            .on_click(
                cx.listener(move |this, event: &gpui_kit::ClickEvent, window, cx| {
                    if !event.is_keyboard() {
                        this.decide_agent(id, ConfirmationDecision::Approve, window, cx);
                    }
                }),
            )
            .on_a11y_action(gpui_kit::AccessibleAction::Click, move |_, window, cx| {
                accessible(&(), window, cx);
            });
        let reject = self
            .button(
                "agent-reject",
                self.i18n.text("agent.reject"),
                false,
                move |this, window, cx| {
                    this.decide_agent(id, ConfirmationDecision::Reject, window, cx);
                },
                cx,
            )
            .track_focus(&self.agent_confirmation.reject_focus);
        let countdown = self
            .i18n
            .text("agent.countdown")
            .replace("{seconds}", &card.seconds_left().to_string());
        Some(
            div()
                .id("agent-confirm-scrim")
                .absolute()
                .inset_0()
                .occlude()
                .key_context(KeyContext::Overlay.name())
                .flex()
                .items_center()
                .justify_center()
                .p(px(SPACING[3]))
                .bg(rgba(t.foreground << 8 | 0x28))
                .child(
                    div()
                        .id("agent-confirm-dialog")
                        .map(|card| {
                            let state = &self.agent_confirmation;
                            let mut order = vec![state.reject_focus.clone()];
                            if send {
                                order.push(state.save_focus.clone());
                            }
                            order
                                .extend([state.approve_focus.clone(), state.details_focus.clone()]);
                            ui::confirmation::tab_scope(card, order)
                        })
                        .role(gpui_kit::Role::Dialog)
                        .aria_label(title.to_owned())
                        .w_full()
                        .max_w(px(640.))
                        .max_h_full()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .gap(px(SPACING[3]))
                        .p(px(SPACING[4]))
                        .rounded(px(RADII[2]))
                        .border_1()
                        .border_color(rgb(t.border))
                        .bg(rgb(t.surface_raised))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(SPACING[2]))
                                .child(div().text_size(px(FONT_SIZES[5])).child(title.to_owned()))
                                .child(
                                    div()
                                        .text_size(px(FONT_SIZES[1]))
                                        .text_color(rgb(t.muted))
                                        .child(countdown),
                                ),
                        )
                        .children(self.agent_attachment_summary(&card.summary))
                        .child(ui::scroll::region(
                            "agent-confirm-details",
                            self.i18n.text("native.folder.detailsScroll"),
                            &self.agent_confirmation.details_focus,
                            &self.agent_confirmation.details_scroll,
                            self.confirmation_details(&card.summary),
                            t,
                        ))
                        .child(
                            ui::confirmation::footer(t)
                                .child(reject)
                                .when(send, |actions| {
                                    actions.child(
                                        self.button(
                                            "agent-save-draft",
                                            self.i18n.text("agent.save_draft"),
                                            false,
                                            move |this, window, cx| {
                                                this.decide_agent(
                                                    id,
                                                    ConfirmationDecision::SaveDraft,
                                                    window,
                                                    cx,
                                                );
                                            },
                                            cx,
                                        )
                                        .track_focus(&self.agent_confirmation.save_focus),
                                    )
                                })
                                .child(approve),
                        ),
                ),
        )
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_confirmation_has_reject_focus(&self, window: &Window) -> bool {
        self.agent_confirmation.is_open() && self.agent_confirmation.reject_focus.is_focused(window)
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_focus_agent_action(
        &self,
        approve: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if approve {
            self.agent_confirmation.approve_focus.focus(window, cx);
        } else {
            self.agent_confirmation.reject_focus.focus(window, cx);
        }
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_confirmation_is_open(&self) -> bool {
        self.agent_confirmation.is_open()
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_agent_details_focused(&self, window: &Window) -> bool {
        self.agent_confirmation.details_focus.is_focused(window)
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_agent_details_at_end(&self) -> bool {
        let scroll = &self.agent_confirmation.details_scroll;
        let max = scroll.max_offset().y;
        max > px(0.) && scroll.offset().y <= -max + px(1.)
    }

    fn confirmation_details(&self, summary: &ConfirmationSummary) -> Div {
        let list = div().flex().flex_col().gap(px(SPACING[2])).min_w_0();
        match summary {
            ConfirmationSummary::Send {
                from,
                to,
                cc,
                bcc,
                subject,
                body,
                html,
                attachments,
            } => list
                .child(self.confirmation_field("agent.sender", from.clone()))
                .child(self.confirmation_field("agent.recipient", to.join(", ")))
                .when(!cc.is_empty(), |list| {
                    list.child(self.confirmation_field("agent.cc", cc.join(", ")))
                })
                .when(!bcc.is_empty(), |list| {
                    list.child(self.confirmation_field("agent.bcc", bcc.join(", ")))
                })
                .child(self.confirmation_field("agent.subject", subject.clone()))
                .child(self.confirmation_field("agent.body", body.clone()))
                .when_some(html.as_ref(), |list, html| {
                    list.child(self.confirmation_field("agent.html", html.clone()))
                })
                .when(!attachments.is_empty(), |list| {
                    list.child(self.confirmation_field("agent.attachments", attachments.join("\n")))
                }),
            ConfirmationSummary::Delete { count, preview } => list
                .child(
                    self.i18n
                        .text("agent.delete_count")
                        .replace("{count}", &count.to_string()),
                )
                .children(preview.iter().map(|(subject, sender)| {
                    div().child(subject.clone()).child(
                        div()
                            .text_color(rgb(self.theme.muted))
                            .child(sender.clone()),
                    )
                })),
        }
    }

    fn agent_attachment_summary(&self, summary: &ConfirmationSummary) -> Option<Div> {
        let ConfirmationSummary::Send { attachments, .. } = summary else {
            return None;
        };
        let label = self
            .i18n
            .text("native.b4.attachmentCount")
            .replace("{count}", &attachments.len().to_string());
        Some(
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap(px(SPACING[0]))
                .rounded(px(RADII[1]))
                .border_1()
                .border_color(rgb(self.theme.border_soft))
                .p(px(SPACING[2]))
                .child(
                    div()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(label),
                )
                .when(!attachments.is_empty(), |summary| {
                    summary.child(
                        div()
                            .min_w_0()
                            .text_size(px(FONT_SIZES[1]))
                            .line_clamp(3)
                            .child(attachments.join(" · ")),
                    )
                }),
        )
    }
}
