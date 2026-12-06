use super::{
    icons::IconName, operations::Undo, overlays::Overlay, reader::MailSelection, shell::Shell,
};
use gpui_kit::{
    Context, InteractiveElement, ParentElement, StatefulInteractiveElement as _, Styled, div, px,
    rgb,
};
use mailbox_service::dtos::AccountDto;
use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};
use uuid::Uuid;

#[derive(Default)]
pub(super) struct MoveFeedback {
    batches: VecDeque<MoveBatch>,
    early: HashMap<Uuid, MoveResult>,
    expanded: bool,
}

struct MoveBatch {
    id: Uuid,
    accounts: String,
    target: String,
    submitting: usize,
    pending: HashMap<Uuid, PendingMove>,
    completed: usize,
    failures: Vec<String>,
    unknown: HashMap<Uuid, PendingMove>,
    undo: Vec<Undo>,
    undo_until: Instant,
}

#[derive(Default)]
pub(super) struct PendingMove {
    pub(super) subject: String,
    pub(super) source: String,
    pub(super) undo: Option<Undo>,
}

enum MoveResult {
    Confirmed,
    Rejected(String),
    Unknown,
}

impl MoveBatch {
    fn settle(&mut self, id: Uuid, result: MoveResult, moved: PendingMove) {
        match result {
            MoveResult::Confirmed => {
                self.completed += 1;
                if let Some(undo) = moved.undo {
                    if self.undo_until <= Instant::now() {
                        self.undo.clear();
                    }
                    self.undo.push(undo);
                    self.undo_until = Instant::now() + Duration::from_secs(10);
                }
            }
            MoveResult::Rejected(reason) => self.failures.push(if moved.subject.is_empty() {
                reason
            } else {
                format!("{}\n{reason}", moved.subject)
            }),
            MoveResult::Unknown => {
                self.unknown.insert(id, moved);
            }
        }
    }
}

impl MoveFeedback {
    fn visible_batches(&self) -> impl Iterator<Item = &MoveBatch> {
        let shown = if self.expanded { usize::MAX } else { 1 };
        self.batches.iter().rev().take(shown)
    }

    #[cfg(feature = "ui-harness")]
    pub(super) fn example_batches(&mut self) {
        for (index, folder) in ["Archive", "2024 Projects", "Receipts", "Studio"]
            .into_iter()
            .enumerate()
        {
            let id = self.start(index + 1, &[], &[], folder.to_owned());
            if index < 3 {
                self.committed(id, index + 1, Vec::new(), Vec::new(), Vec::new());
            }
        }
    }

    pub(super) fn start(
        &mut self,
        count: usize,
        rows: &[MailSelection],
        accounts: &[AccountDto],
        target: String,
    ) -> Uuid {
        let names = accounts
            .iter()
            .filter(|account| rows.iter().any(|row| row.account_id == account.account_id))
            .map(|account| account.display_name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let id = Uuid::new_v4();
        self.expanded = false;
        self.batches.push_back(MoveBatch {
            id,
            accounts: names,
            target,
            submitting: count,
            pending: HashMap::new(),
            completed: 0,
            failures: Vec::new(),
            unknown: HashMap::new(),
            undo: Vec::new(),
            undo_until: Instant::now(),
        });
        id
    }

    pub(super) fn committed(
        &mut self,
        id: Uuid,
        successes: usize,
        pending: Vec<(Uuid, PendingMove)>,
        failures: Vec<String>,
        undo: Vec<Undo>,
    ) {
        let Some(batch) = self.batches.iter_mut().find(|batch| batch.id == id) else {
            return;
        };
        batch.submitting = 0;
        batch.completed = successes.saturating_sub(pending.len());
        batch.failures = failures;
        batch.undo = undo;
        batch.undo_until = Instant::now() + Duration::from_secs(10);
        for (operation, moved) in pending {
            if let Some(result) = self.early.remove(&operation) {
                batch.settle(operation, result, moved);
            } else {
                batch.pending.insert(operation, moved);
            }
        }
        if self.batches.iter().all(|batch| batch.submitting == 0) {
            self.early.clear();
        }
    }

    pub(super) fn resolve(&mut self, id: Uuid, confirmed: bool, rejection: Option<String>) {
        let result = if confirmed {
            MoveResult::Confirmed
        } else if let Some(reason) = rejection {
            MoveResult::Rejected(reason)
        } else {
            MoveResult::Unknown
        };
        for batch in &mut self.batches {
            if let Some(moved) = batch
                .pending
                .remove(&id)
                .or_else(|| batch.unknown.remove(&id))
            {
                batch.settle(id, result, moved);
                return;
            }
        }
        if self.batches.iter().any(|batch| batch.submitting > 0) {
            self.early.insert(id, result);
        }
    }
}

impl Shell {
    pub(super) fn redraw_move_undo_expiry(window: &gpui_kit::Window, cx: &mut Context<Self>) {
        let executor = cx.background_executor().clone();
        cx.spawn_in(window, async move |weak, cx| {
            executor.timer(Duration::from_secs(10)).await;
            let _ = weak.update_in(cx, |_, _, cx| cx.notify());
        })
        .detach();
    }
    pub(super) fn has_move_feedback(&self) -> bool {
        !self.move_feedback.batches.is_empty()
    }

    fn undo_move(&mut self, id: Uuid, window: &gpui_kit::Window, cx: &mut Context<Self>) {
        if let Some(batch) = self
            .move_feedback
            .batches
            .iter_mut()
            .find(|batch| batch.id == id)
            && batch.undo_until > Instant::now()
        {
            let undo = std::mem::take(&mut batch.undo);
            self.run_undo(undo, window, cx);
        }
    }

    #[cfg(feature = "ui-harness")]
    pub(super) fn contract_undo_move(&mut self, window: &gpui_kit::Window, cx: &mut Context<Self>) {
        if let Some(id) = self.move_feedback.batches.back().map(|batch| batch.id) {
            self.undo_move(id, window, cx);
        }
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_move_counts(&self) -> Vec<(usize, usize, usize, usize)> {
        self.move_feedback
            .batches
            .iter()
            .map(|batch| {
                (
                    batch.submitting + batch.pending.len(),
                    batch.completed,
                    batch.failures.len(),
                    batch.unknown.len(),
                )
            })
            .collect()
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_move_expanded(&self) -> bool {
        self.move_feedback.expanded && self.move_feedback.visible_batches().count() == 4
    }

    #[allow(clippy::too_many_lines, reason = "一行移动提示的全部可用动作集中定义")]
    pub(super) fn move_feedback_view(&self, cx: &Context<Self>) -> impl gpui_kit::IntoElement {
        let mut panel = div()
            .flex_shrink_0()
            .bg(rgb(self.theme.surface_raised))
            .border_t_1()
            .border_color(rgb(self.theme.border));
        let mut notices = div()
            .id("message-move-feedback")
            .max_h(px(112.))
            .overflow_y_scroll();
        let older = self.move_feedback.batches.len().saturating_sub(1);
        for batch in self.move_feedback.visible_batches() {
            let id = batch.id;
            let pending = batch.submitting + batch.pending.len();
            let counts = [
                ("native.folder.moveProgress", pending),
                ("native.folder.moveDone", batch.completed),
                ("native.folder.moveRejected", batch.failures.len()),
                ("native.folder.moveVerify", batch.unknown.len()),
            ];
            let status = counts
                .into_iter()
                .filter(|(_, count)| *count > 0)
                .map(|(key, count)| self.i18n.text(key).replace("{count}", &count.to_string()))
                .collect::<Vec<_>>()
                .join(" · ");
            let mut row = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(8.))
                .min_h(px(30.))
                .child(
                    div().flex_1().min_w_0().child(status).child(
                        div()
                            .text_xs()
                            .truncate()
                            .text_color(rgb(self.theme.muted))
                            .child(if batch.accounts.is_empty() {
                                batch.target.clone()
                            } else {
                                format!("{} → {}", batch.accounts, batch.target)
                            }),
                    ),
                );
            if !batch.failures.is_empty() {
                let detail = batch.failures.join("\n");
                row = row.child(self.button(
                    format!("move-details-{id}"),
                    self.i18n.text("native.folder.operationDetails"),
                    false,
                    move |this, window, cx| {
                        this.show_overlay(Overlay::Text(detail.clone()), window, cx);
                    },
                    cx,
                ));
            }
            if !batch.unknown.is_empty() {
                let detail = format!(
                    "{}\n\n{}",
                    self.i18n.text("native.folder.moveCheckHelp"),
                    batch
                        .unknown
                        .iter()
                        .map(|(id, row)| format!(
                            "{}\n{} → {} · {id}",
                            row.subject,
                            self.folder_label(&row.source),
                            batch.target
                        ))
                        .collect::<Vec<_>>()
                        .join("\n")
                );
                row = row.child(self.button(
                    format!("move-outbox-{id}"),
                    self.i18n.text("native.folder.moveCheck"),
                    false,
                    move |this, window, cx| {
                        this.show_overlay(Overlay::Text(detail.clone()), window, cx);
                    },
                    cx,
                ));
                row = row.child(self.button(
                    format!("move-queue-{id}"),
                    self.i18n.text("native.folder.moveQueue"),
                    false,
                    |this, window, cx| {
                        this.scope(
                            crate::state::MailScope::Outbox,
                            "",
                            crate::state::QuickFilter::All,
                            window,
                            cx,
                        );
                    },
                    cx,
                ));
            }
            if pending == 0 && batch.undo_until > Instant::now() && !batch.undo.is_empty() {
                row = row.child(self.button(
                    format!("move-undo-{id}"),
                    super::tr(self.i18n, "撤销", "Undo"),
                    false,
                    move |this, window, cx| this.undo_move(id, window, cx),
                    cx,
                ));
            }
            if pending == 0 {
                row = row.child(self.icon_button(
                    format!("move-dismiss-{id}"),
                    self.i18n.text("native.shell.dismiss"),
                    IconName::X,
                    move |this, _, cx| {
                        this.move_feedback.batches.retain(|batch| batch.id != id);
                        cx.notify();
                    },
                    cx,
                ));
            }
            notices = notices.child(row);
        }
        panel = panel.child(notices);
        if older > 0 {
            let label = if self.move_feedback.expanded {
                self.i18n.text("native.folder.moveHideOlder").to_owned()
            } else {
                self.i18n
                    .text("native.folder.moveOlder")
                    .replace("{count}", &older.to_string())
            };
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .px(px(8.))
                    .children(self.move_feedback.expanded.then(|| {
                        div()
                            .text_xs()
                            .text_color(rgb(self.theme.muted))
                            .child(self.i18n.text("native.folder.moveOlderScroll"))
                    }))
                    .child({
                        let button = self.button(
                            "older-move-batches",
                            label,
                            false,
                            |this, _, cx| {
                                this.move_feedback.expanded = !this.move_feedback.expanded;
                                cx.notify();
                            },
                            cx,
                        );
                        #[cfg(feature = "ui-harness")]
                        let button = crate::harness::control_target("older-move-batches", button);
                        button
                    }),
            );
        }
        panel
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_batches_keep_latest_visible_and_names_distinct() {
        let mut feedback = MoveFeedback::default();
        for (index, name) in ["A", "B", "C", "D"].into_iter().enumerate() {
            feedback.start(index + 1, &[], &[], name.into());
        }
        assert_eq!(
            feedback
                .visible_batches()
                .map(|batch| (batch.target.as_str(), batch.submitting))
                .collect::<Vec<_>>(),
            [("D", 4)]
        );
        feedback.expanded = true;
        assert_eq!(
            feedback
                .visible_batches()
                .map(|batch| batch.target.as_str())
                .collect::<Vec<_>>(),
            ["D", "C", "B", "A"]
        );
    }

    #[test]
    fn consecutive_moves_keep_rejection_and_confirmation_even_when_reply_arrives_first() {
        let mut feedback = MoveFeedback::default();
        let first = feedback.start(1, &[], &[], "Archive".to_owned());
        let second = feedback.start(1, &[], &[], "Archive".to_owned());
        let first_op = Uuid::new_v4();
        let second_op = Uuid::new_v4();
        feedback.resolve(first_op, false, Some("permission denied".to_owned()));
        feedback.committed(
            first,
            1,
            vec![(first_op, PendingMove::default())],
            Vec::new(),
            Vec::new(),
        );
        feedback.committed(
            second,
            1,
            vec![(second_op, PendingMove::default())],
            Vec::new(),
            Vec::new(),
        );
        assert_eq!(feedback.batches[1].completed, 0);
        feedback.resolve(second_op, true, None);
        assert_eq!(feedback.batches[0].failures, ["permission denied"]);
        assert_eq!(feedback.batches[0].completed, 0);
        assert_eq!(feedback.batches[1].completed, 1);
        assert!(feedback.batches[1].failures.is_empty());
    }
}
