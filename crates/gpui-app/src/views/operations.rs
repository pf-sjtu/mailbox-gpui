//! 邮件组织操作、逐项回执和受时限约束的撤销。

use super::{icons::IconName, reader::MailSelection, shell::Shell, tr};
use crate::state::MailScope;
use gpui_kit::{Context, Div, IntoElement, Window};
use mailbox_service::{
    dtos::{MessageBatchActionDto, MessageBatchRequestDto, MessageUpdateFlagsRequestDto},
    message::{self, MessageSnoozeRequestDto},
};
use std::{
    collections::{BTreeMap, HashSet},
    time::{Duration, Instant},
};

#[derive(Clone)]
pub(super) enum Operation {
    Read(bool),
    Star(bool),
    Archive,
    Delete,
    Move(String),
    AddLabel(String),
    RemoveLabel(String),
    Snooze(Option<i64>),
}

#[derive(Clone)]
pub(super) enum Undo {
    Read(String, bool),
    Move(String, String),
    Star(String, bool),
    Snooze(String, Option<i64>),
    DelayedSend(String),
}

pub(super) struct Feedback {
    pub(super) text: String,
    failures: Vec<String>,
    undo: Vec<Undo>,
    expires: Instant,
    pub(super) retry_empty: Option<String>,
}

#[derive(Clone, Default)]
pub(super) struct OutboxRow {
    pub id: String,
    pub subject: Option<String>,
    pub status: String,
    pub error: Option<String>,
    pub epoch: i64,
    pub account: String,
    pub draft: Option<String>,
    pub account_label: String,
    pub kind: String,
    pub operation: Option<String>,
    pub target: Option<String>,
    pub source: Option<String>,
    pub local_mail: Option<String>,
    pub current_folder: Option<String>,
    pub attempts: u32,
    pub verified_at: Option<i64>,
    pub recipients: String,
    pub body: String,
    pub verification_history: Vec<(i64, String)>,
}

impl Shell {
    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_feedback(&self) -> Option<&str> {
        self.feedback
            .as_ref()
            .map(|feedback| feedback.text.as_str())
    }

    #[cfg(feature = "ui-harness")]
    pub(super) fn contract_feedback(&self, failures: usize, undo: usize) -> bool {
        self.feedback.as_ref().is_some_and(|feedback| {
            feedback.failures.len() == failures && feedback.undo.len() == undo
        })
    }

    #[cfg(feature = "ui-harness")]
    pub(super) fn contract_undo(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.undo_feedback(window, cx);
    }

    #[allow(
        clippy::too_many_lines,
        reason = "同步装载队列字段、关联预览及界面代次"
    )]
    pub(super) fn refresh_outbox(&mut self, window: &Window, cx: &Context<Self>) {
        if self.list_pending {
            self.list_refresh_queued = true;
            return;
        }
        self.list_pending = true;
        let generation = self.list_generation.advance();
        let has_search = self.query.search_text().is_some();
        let accounts: Vec<_> = self
            .state
            .accounts
            .iter()
            .map(|entry| {
                let display = entry.display_name.trim();
                let label = if display.is_empty() || display.eq_ignore_ascii_case(&entry.email) {
                    entry.email.clone()
                } else {
                    format!("{display} · {}", entry.email)
                };
                (entry.account_id.clone(), label)
            })
            .collect();
        self.task(
            async move {
                let mut rows = Vec::new();
                let mut error = None;
                for (account, account_label) in accounts {
                    let Ok(account_id) = account.parse() else {
                        continue;
                    };
                    match message::active_outbox_list(account_id).await {
                        Ok(entries) => {
                            let indexed_recipients = if has_search {
                                let ids = entries
                                    .iter()
                                    .filter(|entry| entry.kind == "writeback")
                                    .filter_map(|entry| {
                                        entry.local_message_id.as_deref()?.parse().ok()
                                    })
                                    .collect();
                                message::outbox_indexed_recipients(account_id, ids)
                                    .await
                                    .unwrap_or_default()
                            } else {
                                std::collections::HashMap::new()
                            };
                            let mut previews =
                                if entries.iter().any(|entry| entry.kind != "writeback") {
                                    message::outbox_draft_previews(account_id)
                                        .await
                                        .unwrap_or_default()
                                } else {
                                    std::collections::HashMap::new()
                                };
                            rows.extend(entries.into_iter().map(|entry| {
                                let preview = previews.remove(&entry.id);
                                let subject = entry.subject.or_else(|| {
                                    preview.as_ref().map(|entry| entry.subject.clone())
                                });
                                let (recipients, body) = preview.map_or_else(
                                    || {
                                        let recipients = entry
                                            .local_message_id
                                            .as_deref()
                                            .and_then(|id| id.parse::<uuid::Uuid>().ok())
                                            .and_then(|id| indexed_recipients.get(&id))
                                            .cloned()
                                            .unwrap_or_default();
                                        (recipients, entry.preview.unwrap_or_default())
                                    },
                                    |preview| (preview.recipients, preview.body),
                                );
                                OutboxRow {
                                    id: entry.id,
                                    subject,
                                    status: entry.status,
                                    error: entry.error,
                                    epoch: entry.epoch,
                                    draft: entry.resumable_draft_id.map(|id| id.to_string()),
                                    account: account.clone(),
                                    account_label: account_label.clone(),
                                    kind: entry.kind,
                                    operation: entry.operation,
                                    target: entry.target_folder_id,
                                    source: entry.source_folder_id,
                                    local_mail: entry.local_message_id,
                                    current_folder: entry.current_folder_id,
                                    attempts: entry.attempts,
                                    verified_at: entry.verified_at,
                                    recipients,
                                    body,
                                    verification_history: entry
                                        .verification_history
                                        .into_iter()
                                        .map(|check| (check.epoch, check.code))
                                        .collect(),
                                }
                            }));
                        }
                        Err(problem) => error = Some(problem.to_string()),
                    }
                }
                rows.sort_by_key(|row| std::cmp::Reverse(row.epoch));
                (rows, error)
            },
            window,
            cx,
            move |this, (rows, error), window, cx| {
                if !this.list_generation.accepts(generation)
                    || this.query.scope != MailScope::Outbox
                {
                    return;
                }
                this.list_pending = false;
                this.outbox_ui.attention = rows.iter().filter(|row| row.needs_attention()).count();
                this.outbox_ui
                    .checked
                    .retain(|id| rows.iter().any(|row| &row.id == id));
                this.outbox = rows;
                this.list_error = error;
                if std::mem::take(&mut this.list_refresh_queued) {
                    this.refresh_outbox(window, cx);
                }
                cx.notify();
            },
        );
    }

    pub(super) fn candidates(&self, batch: bool) -> Vec<MailSelection> {
        if batch {
            self.state
                .messages
                .iter()
                .filter(|row| self.state.checked.contains(&row.message_id))
                .map(MailSelection::from)
                .collect()
        } else {
            self.reading
                .as_ref()
                .map(|reading| vec![reading.mail.clone()])
                .unwrap_or_default()
        }
    }

    pub(super) fn operate(
        &mut self,
        op: Operation,
        rows: Vec<MailSelection>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.writable() || rows.is_empty() {
            return;
        }
        let targets: BTreeMap<_, _> = self
            .state
            .folders
            .iter()
            .filter_map(|(account, folders)| {
                folders
                    .iter()
                    .find(|folder| {
                        folder.special_use.as_deref()
                            == Some(if matches!(op, Operation::Delete) {
                                "trash"
                            } else {
                                "archive"
                            })
                    })
                    .map(|folder| (account.clone(), folder.folder_id.clone()))
            })
            .collect();
        let move_target = match &op {
            Operation::Move(folder) => Some(self.folder_label(folder)),
            Operation::Archive => Some(tr(self.i18n, "归档", "Archive").to_owned()),
            _ => None,
        };
        let move_id = move_target.map(|target| {
            self.move_feedback
                .start(rows.len(), &rows, &self.state.accounts, target)
        });
        cx.notify();
        self.task(
            async move { apply_operation(op, rows, targets).await },
            window,
            cx,
            move |this, outcome, window, cx| this.handle_outcome(outcome, move_id, window, cx),
        );
    }

    fn handle_outcome(
        &mut self,
        outcome: Outcome,
        move_id: Option<uuid::Uuid>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.state
            .checked
            .retain(|id| !outcome.success.contains(id));
        if let Some(reading) = self.reading.as_mut() {
            if let Some(value) = outcome
                .seen
                .filter(|_| outcome.success.contains(&reading.mail.id))
            {
                reading.mail.seen = value;
            }
            if let Some(value) = outcome
                .star
                .filter(|_| outcome.success.contains(&reading.mail.id))
            {
                reading.mail.starred = value;
            }
        }
        let text = format!(
            "{} · {} {}",
            tr(self.i18n, "邮件操作", "Mail operation"),
            outcome.success.len(),
            tr(self.i18n, "项成功", "succeeded")
        );
        if let Some(id) = move_id {
            self.move_feedback.committed(
                id,
                outcome.success.len(),
                outcome.pending_moves,
                outcome.failures,
                outcome.undo,
            );
            Self::redraw_move_undo_expiry(window, cx);
            cx.notify();
        } else {
            let mut undo = outcome.undo;
            undo.extend(
                outcome
                    .pending_moves
                    .into_iter()
                    .filter_map(|(_, moved)| moved.undo),
            );
            self.set_feedback(text, outcome.failures, undo, window, cx);
        }
        self.refresh_navigation(window, cx);
    }

    pub(super) fn report(&mut self, text: String, cx: &mut Context<Self>) {
        self.feedback = Some(Feedback {
            text,
            failures: Vec::new(),
            undo: Vec::new(),
            expires: Instant::now(),
            retry_empty: None,
        });
        cx.notify();
    }

    pub(super) fn set_feedback(
        &mut self,
        text: String,
        failures: Vec<String>,
        undo: Vec<Undo>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let expires = Instant::now() + Duration::from_secs(10);
        if !undo.is_empty() {
            self.task(
                async move {
                    let mut tick = tokio::time::interval(Duration::from_secs(1));
                    for _ in 0..=10 {
                        tick.tick().await;
                    }
                },
                window,
                cx,
                move |this, (), _, cx| {
                    if let Some(feedback) = this
                        .feedback
                        .as_mut()
                        .filter(|feedback| feedback.expires == expires)
                    {
                        feedback.undo.clear();
                    }
                    cx.notify();
                },
            );
            let executor = cx.background_executor().clone();
            cx.spawn_in(window, async move |weak, cx| {
                for _ in 0..9 {
                    executor.timer(Duration::from_secs(1)).await;
                    if !weak
                        .update_in(cx, |this, _, cx| {
                            let active = this
                                .feedback
                                .as_ref()
                                .is_some_and(|feedback| feedback.expires == expires);
                            if active {
                                cx.notify();
                            }
                            active
                        })
                        .unwrap_or(false)
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        self.feedback = Some(Feedback {
            text,
            failures,
            undo,
            expires,
            retry_empty: None,
        });
        cx.notify();
    }

    pub(super) fn feedback_bar(&self, feedback: &Feedback, cx: &Context<Self>) -> Div {
        let mut actions = Vec::new();
        if !feedback.failures.is_empty() {
            let failures = feedback.failures.clone();
            let label = self.i18n.text("native.folder.operationDetails");
            let details = self.button(
                "action-failures",
                label,
                false,
                move |this, window, cx| {
                    this.show_overlay(
                        super::overlays::Overlay::Text(failures.join("\n")),
                        window,
                        cx,
                    );
                },
                cx,
            );
            #[cfg(feature = "ui-harness")]
            let details = crate::harness::control_target("action-failures", details);
            actions.push(details.into_any_element());
        }
        if let Some(folder) = &feedback.retry_empty {
            let folder = folder.clone();
            actions.push(
                self.button(
                    "retry-empty-folder",
                    self.i18n.text("native.folder.emptyRetry"),
                    false,
                    move |this, window, cx| this.confirm_empty_folder(folder.clone(), window, cx),
                    cx,
                )
                .into_any_element(),
            );
        }
        let remaining = feedback.expires.saturating_duration_since(Instant::now());
        if !remaining.is_zero() && !feedback.undo.is_empty() {
            let label = format!(
                "{} · {} s",
                tr(self.i18n, "撤销", "Undo"),
                remaining.as_secs() + 1
            );
            actions.push(
                self.button(
                    "action-undo",
                    label,
                    true,
                    |this, w, cx| this.undo_feedback(w, cx),
                    cx,
                )
                .into_any_element(),
            );
        }
        actions.push(
            self.icon_button(
                "action-dismiss",
                self.i18n.text("native.shell.dismiss"),
                IconName::X,
                |this, _, cx| {
                    this.feedback = None;
                    cx.notify();
                },
                cx,
            )
            .into_any_element(),
        );
        super::ui::feedback::toast(feedback.text.clone(), actions, self.theme)
    }

    fn undo_feedback(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.writable() {
            return;
        }
        let Some(feedback) = self
            .feedback
            .take()
            .filter(|feedback| feedback.expires > Instant::now())
        else {
            cx.notify();
            return;
        };
        self.run_undo(feedback.undo, window, cx);
    }

    pub(super) fn run_undo(&self, undo: Vec<Undo>, window: &Window, cx: &mut Context<Self>) {
        self.task(
            async move {
                let mut failures = Vec::new();
                for undo in undo {
                    if let Err(error) = reverse(undo).await {
                        failures.push(error);
                    }
                }
                failures
            },
            window,
            cx,
            |this, failures, w, cx| {
                this.set_feedback(
                    tr(this.i18n, "撤销结果", "Undo result").to_owned(),
                    failures,
                    Vec::new(),
                    w,
                    cx,
                );
                this.refresh_navigation(w, cx);
            },
        );
        cx.notify();
    }
}

#[derive(Default)]
struct Outcome {
    success: HashSet<String>,
    failures: Vec<String>,
    undo: Vec<Undo>,
    seen: Option<bool>,
    star: Option<bool>,
    pending_moves: Vec<(uuid::Uuid, super::move_feedback::PendingMove)>,
}
type BatchGroup = (MessageBatchActionDto, Vec<(MailSelection, Option<Undo>)>);

async fn apply_operation(
    op: Operation,
    rows: Vec<MailSelection>,
    targets: BTreeMap<String, String>,
) -> Outcome {
    let mut result = Outcome::default();
    let mut groups: BTreeMap<Option<String>, BatchGroup> = BTreeMap::new();
    for row in rows {
        let (target, action, undo) = match &op {
            Operation::Read(value) => {
                result.seen = Some(*value);
                (
                    None,
                    if *value {
                        MessageBatchActionDto::MarkRead
                    } else {
                        MessageBatchActionDto::MarkUnread
                    },
                    (row.seen != *value).then(|| Undo::Read(row.id.clone(), row.seen)),
                )
            }
            Operation::Delete => {
                if let Some(target) = targets
                    .get(&row.account_id)
                    .filter(|target| **target != row.folder_id)
                {
                    (
                        Some(target.clone()),
                        MessageBatchActionDto::Move {
                            target_folder_id: target.clone(),
                        },
                        Some(Undo::Move(row.id.clone(), row.folder_id.clone())),
                    )
                } else {
                    (None, MessageBatchActionDto::Delete, None)
                }
            }
            Operation::Move(_) | Operation::Archive => {
                let target = match &op {
                    Operation::Move(id) => Some(id),
                    _ => targets.get(&row.account_id),
                };
                let Some(target) = target else {
                    result
                        .failures
                        .push(format!("{} · archive_destination_unavailable", row.subject));
                    continue;
                };
                (
                    Some(target.clone()),
                    MessageBatchActionDto::Move {
                        target_folder_id: target.clone(),
                    },
                    (row.folder_id != *target)
                        .then(|| Undo::Move(row.id.clone(), row.folder_id.clone())),
                )
            }
            Operation::AddLabel(label) => (
                None,
                MessageBatchActionDto::AddLabels {
                    labels: vec![label.clone()],
                },
                None,
            ),
            Operation::RemoveLabel(label) => (
                None,
                MessageBatchActionDto::RemoveLabels {
                    labels: vec![label.clone()],
                },
                None,
            ),
            Operation::Star(value) => {
                result.star = Some(*value);
                let undo = (row.starred != *value).then(|| Undo::Star(row.id.clone(), row.starred));
                let changed = flags(row.id.clone(), None, Some(*value)).await;
                record(&mut result, row, undo, changed);
                continue;
            }
            Operation::Snooze(until) => {
                let undo = Undo::Snooze(row.id.clone(), row.snoozed);
                let changed = snooze(row.id.clone(), *until).await;
                record(&mut result, row, Some(undo), changed);
                continue;
            }
        };
        groups
            .entry(target)
            .or_insert_with(|| (action, Vec::new()))
            .1
            .push((row, undo));
    }
    apply_batch_groups(groups, &mut result).await;
    result
}

async fn apply_batch_groups(groups: BTreeMap<Option<String>, BatchGroup>, result: &mut Outcome) {
    for (_, (action, group)) in groups {
        for chunk in group.chunks(100) {
            let action = copy_action(&action);
            let ids = chunk.iter().map(|(row, _)| row.id.clone()).collect();
            let response = tokio::task::spawn_blocking(move || {
                message::message_batch(MessageBatchRequestDto {
                    message_ids: ids,
                    action,
                    batch_limit: Some(100),
                })
            })
            .await
            .map_err(|error| error.to_string())
            .and_then(std::convert::identity);
            for (row, undo) in chunk {
                let status = response
                    .as_ref()
                    .map_err(Clone::clone)
                    .and_then(|response| {
                        response
                            .failures
                            .iter()
                            .find(|failure| failure.message_id == row.id)
                            .map_or(Ok(()), |failure| Err(failure.error.clone()))
                    });
                let undo = if let Some(operation) = response
                    .as_ref()
                    .ok()
                    .and_then(|response| response.queued_moves.get(&row.id))
                {
                    result.pending_moves.push((
                        *operation,
                        super::move_feedback::PendingMove {
                            subject: row.subject.clone(),
                            source: row.folder_id.clone(),
                            undo: undo.clone(),
                        },
                    ));
                    None
                } else {
                    undo.clone()
                };
                record(result, row.clone(), undo, status);
            }
        }
    }
}

fn copy_action(action: &MessageBatchActionDto) -> MessageBatchActionDto {
    match action {
        MessageBatchActionDto::MarkRead => MessageBatchActionDto::MarkRead,
        MessageBatchActionDto::MarkUnread => MessageBatchActionDto::MarkUnread,
        MessageBatchActionDto::Delete => MessageBatchActionDto::Delete,
        MessageBatchActionDto::DeletePermanently => MessageBatchActionDto::DeletePermanently,
        MessageBatchActionDto::Move { target_folder_id } => MessageBatchActionDto::Move {
            target_folder_id: target_folder_id.clone(),
        },
        MessageBatchActionDto::AddLabels { labels } => MessageBatchActionDto::AddLabels {
            labels: labels.clone(),
        },
        MessageBatchActionDto::RemoveLabels { labels } => MessageBatchActionDto::RemoveLabels {
            labels: labels.clone(),
        },
        MessageBatchActionDto::MarkJunk => MessageBatchActionDto::MarkJunk,
    }
}

fn record(
    outcome: &mut Outcome,
    row: MailSelection,
    undo: Option<Undo>,
    status: Result<(), String>,
) {
    match status {
        Ok(()) => {
            outcome.success.insert(row.id);
            outcome.undo.extend(undo);
        }
        Err(error) => outcome.failures.push(format!("{} · {error}", row.subject)),
    }
}

async fn flags(id: String, seen: Option<bool>, flagged: Option<bool>) -> Result<(), String> {
    message::message_update_flags(MessageUpdateFlagsRequestDto {
        message_id: id,
        seen,
        flagged,
        pinned: None,
        labels: None,
    })
    .await
    .map(|_| ())
}

async fn snooze(id: String, until: Option<i64>) -> Result<(), String> {
    message::message_snooze(MessageSnoozeRequestDto {
        message_id: id,
        snoozed_until_epoch: until,
    })
    .await
    .map(|_| ())
}

async fn reverse(undo: Undo) -> Result<(), String> {
    match undo {
        Undo::Read(id, value) => flags(id, Some(value), None).await,
        Undo::Star(id, value) => flags(id, None, Some(value)).await,
        Undo::Snooze(id, until) => snooze(id, until).await,
        Undo::Move(message_id, target_folder_id) => tokio::task::spawn_blocking(move || {
            message::message_move(mailbox_service::dtos::MessageMoveRequestDto {
                message_id,
                target_folder_id,
            })
            .map(|_| ())
        })
        .await
        .map_err(|error| error.to_string())?,
        Undo::DelayedSend(scheduled_send_id) => message::compose_cancel_scheduled(
            mailbox_service::dtos::ComposeCancelScheduledRequestDto { scheduled_send_id },
        )
        .map(|_| ()),
    }
}

#[cfg(test)]
mod tests {
    use super::{Outcome, Undo, record};
    use crate::views::reader::MailSelection;

    #[test]
    fn partial_batch_only_keeps_successful_inverse_actions() {
        let mut outcome = Outcome::default();
        let row = |id: &str| MailSelection {
            id: id.to_owned(),
            subject: id.to_owned(),
            ..MailSelection::default()
        };
        record(
            &mut outcome,
            row("first"),
            Some(Undo::Read("first".to_owned(), false)),
            Ok(()),
        );
        record(
            &mut outcome,
            row("second"),
            Some(Undo::Read("second".to_owned(), false)),
            Err("READ_ONLY".to_owned()),
        );
        assert_eq!(outcome.success.len(), 1);
        assert_eq!(outcome.failures, ["second · READ_ONLY"]);
        assert!(matches!(&outcome.undo[..], [Undo::Read(id, false)] if id == "first"));
    }
}
