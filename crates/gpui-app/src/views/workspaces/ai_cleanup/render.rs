//! 清理队列、当前候选和逐封回执。

use crate::actions::catalog::ActionId as Id;
use crate::views::ui::{self, view_state};
use gpui_kit::{
    Context, Div, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, div,
};
use mailbox_service::dtos::AiCleanupCandidateDto;

use super::{Resolution, WorkspacesView};
use crate::views::workspaces::{
    row_target::{self, ToolObject, ToolRowScope, ToolTarget},
    widgets::{column, row},
};
mod menu;

impl WorkspacesView {
    #[expect(
        clippy::too_many_lines,
        reason = "视图按阅读顺序声明控件、状态和对应动作"
    )]
    pub(in crate::views::workspaces) fn render_cleanup(&self, cx: &Context<Self>) -> Div {
        let state = &self.ai.cleanup;
        let theme = self.snapshot.theme;
        let mut scores = ui::segmented(theme)
            .id("ai-cleanup-scores")
            .role(gpui_kit::Role::RadioGroup)
            .aria_label(self.text("最高分", "Maximum score"));
        for score in 0..=5_u8 {
            scores = scores.child(self.on_control(
                ui::segment(
                    ("ai-threshold", usize::from(score)),
                    format!("{score}"),
                    score == state.threshold,
                    theme,
                ),
                self.idle(),
                move |this, w, cx| {
                    this.ai.cleanup.threshold = score;
                    this.refresh(false, w, cx);
                },
                cx,
            ));
        }
        let writable = state
            .rows
            .iter()
            .any(|row| self.account_write(&row.message.account_id));
        let can_undo = self.can_undo_cleanup();
        column()
            .child(
                row()
                    .child(self.hint(format!(
                        "{} · {}",
                        self.snapshot.i18n.text("native.b3.toReview"),
                        state.rows.len()
                    )))
                    .child(self.button(
                        "ai-cleanup-filters",
                        if state.filters_open {
                            self.snapshot.i18n.text("native.b3.hideFilters")
                        } else {
                            self.snapshot.i18n.text("native.b3.showFilters")
                        },
                        false,
                        self.idle(),
                        |this, _, cx| {
                            this.ai.cleanup.filters_open = !this.ai.cleanup.filters_open;
                            cx.notify();
                        },
                        cx,
                    )),
            )
            .children(state.filters_open.then(|| {
                column()
                    .child(
                        row()
                            .child(self.button(
                                "ai-all-accounts",
                                self.text("所有账户", "All accounts"),
                                false,
                                self.idle(),
                                |this, w, cx| {
                                    this.ai.cleanup.account = None;
                                    this.ai.cleanup.rows.clear();
                                    this.load_cleanup(w, cx);
                                },
                                cx,
                            ))
                            .child(self.account_controls(state.account.as_deref(), cx)),
                    )
                    .child(
                        row()
                            .child(self.hint(self.text("最高分", "Maximum score")))
                            .child(scores),
                    )
            }))
            .children(self.cached_read_failure(
                !state.rows.is_empty(),
                self.text(
                    "读取清理候选未完成",
                    "Cleanup candidates could not be loaded",
                ),
                cx,
            ))
            .child(match self.list_state(!state.rows.is_empty()) {
                view_state::ListState::Content => self.render_current_candidate(&state.rows[0], cx),
                view_state::ListState::Failed => self.list_failure(
                    self.snapshot
                        .i18n
                        .text("native.b3.couldntLoadCleanupCandidates"),
                    self.snapshot
                        .i18n
                        .text("native.b3.candidatesForTheCurrentAccountAndScoreRange"),
                    cx,
                ),
                view_state::ListState::Loading => {
                    self.hint(self.snapshot.i18n.text("native.b3.loadingCandidates"))
                }
                view_state::ListState::Empty => view_state::empty(
                    self.snapshot.i18n.text("native.b3.noCleanupCandidatesHere"),
                    self.snapshot
                        .i18n
                        .text("native.b3.thereAreNoMessagesToReviewForThis"),
                    self.button(
                        "ai-empty-filters",
                        self.snapshot.i18n.text("native.b3.adjustFilters"),
                        false,
                        self.idle(),
                        |this, _, cx| {
                            this.ai.cleanup.filters_open = true;
                            cx.notify();
                        },
                        cx,
                    )
                    .into_any_element(),
                    theme,
                ),
            })
            .children((can_undo || writable).then(|| {
                row()
                    .child({
                        let label = self.cleanup_shortcut_label(Id::CleanupUndo);
                        let button = self.button(
                            "ai-cleanup-undo",
                            label.clone(),
                            false,
                            can_undo,
                            Self::undo_candidate,
                            cx,
                        );
                        if let Some(reason) = self.cleanup_undo_reason() {
                            crate::views::ui::tooltip(
                                button.aria_label(format!("{label} · {reason}")),
                                reason,
                            )
                        } else {
                            button
                        }
                    })
                    .child(self.button(
                        "ai-cleanup-batch",
                        self.text("批量清理", "Bulk cleanup"),
                        false,
                        writable,
                        Self::confirm_cleanup,
                        cx,
                    ))
            }))
            .children(state.rows.iter().skip(1).map(|row| {
                let scope = ToolRowScope::single(cleanup_target(row));
                row_target::anchor(
                    self.hint(format!("{} · {}/5", row.message.subject, row.importance))
                        .truncate(),
                    &scope,
                )
            }))
            .children((!state.receipts.is_empty()).then(|| {
                self.card()
                    .child(self.heading(self.text("逐封清理回执", "Cleanup results")))
                    .children(state.receipts.iter().map(|r| {
                        let status = match &r.result {
                            Ok(Some(_)) => {
                                self.text("已移至废纸篓，等待同步", "Moved to Trash, sync pending")
                            }
                            Ok(None) => self.text("已移至废纸篓", "Moved to Trash"),
                            Err(error) => error,
                        };
                        self.hint(format!("{} · {status}", r.subject))
                    }))
            }))
    }

    fn render_current_candidate(
        &self,
        candidate: &AiCleanupCandidateDto,
        cx: &Context<Self>,
    ) -> Div {
        let mail = &candidate.message;
        let id = mail.message_id.clone();
        let writable = self.account_write(&mail.account_id);
        let decision =
            |id: &'static str,
             title,
             primary,
             enabled,
             action: fn(&mut Self, &mut gpui_kit::Window, &mut Context<Self>)| {
                let button = self.button(id, title, primary, enabled, action, cx);
                #[cfg(feature = "ui-harness")]
                return crate::harness::control_target(id, button).into_any_element();
                #[cfg(not(feature = "ui-harness"))]
                button.into_any_element()
            };
        let target = cleanup_target(candidate);
        let scope = ToolRowScope {
            trigger: target.clone(),
            selected: vec![target],
        };
        let menu = self.current_cleanup_menu(&mail.message_id, writable, cx);
        let anchor = self.menu_row(
            row_target::anchor(self.card(), &scope),
            &scope,
            mail.subject.clone(),
            menu,
        );
        div().child(
            anchor
                .child(self.heading(mail.subject.clone()).truncate())
                .child(self.hint(format!(
                    "{} · {}/5",
                    mail.from_address, candidate.importance
                )))
                .child(div().line_clamp(2).child(candidate.summary.clone()))
                .child(
                    row()
                        .child(decision(
                            "ai-keep",
                            self.cleanup_shortcut_label(Id::CleanupKeep),
                            true,
                            writable,
                            Self::keep_candidate,
                        ))
                        .child(decision(
                            "ai-skip",
                            self.cleanup_shortcut_label(Id::CleanupSkip),
                            false,
                            self.idle(),
                            Self::skip_candidate,
                        ))
                        .child(decision(
                            "ai-trash",
                            self.cleanup_shortcut_label(Id::CleanupTrash),
                            false,
                            writable,
                            Self::delete_one_candidate,
                        )),
                )
                .child(
                    self.button(
                        "ai-open-message",
                        self.text("查看原邮件", "Open email"),
                        false,
                        self.idle(),
                        move |this, w, cx| this.open_mail(id.clone(), w, cx),
                        cx,
                    )
                    .self_start(),
                ),
        )
    }
}

fn cleanup_target(row: &AiCleanupCandidateDto) -> ToolTarget {
    ToolTarget::new(
        ToolObject::CleanupMessage,
        row.message.message_id.clone(),
        Some(row.message.account_id.clone()),
    )
}
