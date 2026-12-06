//! AI 清理工作队列、失败留位和撤销。

mod render;

use gpui_kit::{Context, Window};
use mailbox_service::{
    ai::triage::{ai_cleanup_candidates, ai_message_keep, ai_message_unkeep},
    dtos::{
        AiCleanupCandidateDto, AiCleanupCandidatesRequestDto, AiMessageSummaryRequestDto,
        FolderListRequestDto, MessageMoveRequestDto,
    },
    folder::folder_list,
    message::message_move,
};
use std::collections::HashMap;

use super::{WorkspacesView, logic::restore_position};

pub(super) struct Cleanup {
    filters_open: bool,
    account: Option<String>,
    threshold: u8,
    rows: Vec<AiCleanupCandidateDto>,
    undo: Vec<Undo>,
    receipts: Vec<Receipt>,
}

impl Default for Cleanup {
    fn default() -> Self {
        Self {
            filters_open: false,
            account: None,
            threshold: 1,
            rows: Vec::new(),
            undo: Vec::new(),
            receipts: Vec::new(),
        }
    }
}

#[cfg(feature = "ui-harness")]
#[path = "../../harness/b3_cleanup_contract.rs"]
mod harness_cleanup;

struct Undo {
    row: AiCleanupCandidateDto,
    position: usize,
    action: Resolution,
}

#[derive(Clone, Copy)]
enum Resolution {
    Removed,
    Kept,
    Skipped,
}

struct Receipt {
    id: String,
    subject: String,
    result: Result<Option<String>, String>,
}

#[derive(Clone)]
struct DeleteTarget {
    id: String,
    account: String,
    origin: String,
    subject: String,
}

impl From<&AiCleanupCandidateDto> for DeleteTarget {
    fn from(row: &AiCleanupCandidateDto) -> Self {
        let mail = &row.message;
        Self {
            id: mail.message_id.clone(),
            account: mail.account_id.clone(),
            origin: mail.folder_id.clone(),
            subject: mail.subject.clone(),
        }
    }
}

impl WorkspacesView {
    pub(super) fn select_ai_account(&mut self, id: String) {
        self.ai.cleanup.account = Some(id);
        self.ai.cleanup.rows.clear();
    }

    pub(super) fn load_cleanup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let threshold = self.ai.cleanup.threshold;
        let account = self.ai.cleanup.account.clone();
        self.read(
            ai_cleanup_candidates(AiCleanupCandidatesRequestDto {
                threshold: Some(threshold),
                limit: Some(2000),
            }),
            move |this, mut rows, _, _| {
                rows.retain(|row| {
                    account
                        .as_ref()
                        .is_none_or(|id| *id == row.message.account_id)
                        && !this
                            .ai
                            .cleanup
                            .undo
                            .iter()
                            .any(|item| item.row.message.message_id == row.message.message_id)
                });
                this.ai.cleanup.rows = rows;
            },
            window,
            cx,
        );
    }

    pub(super) fn skip_candidate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.idle() && !self.ai.cleanup.rows.is_empty() {
            let row = self.ai.cleanup.rows.remove(0);
            self.ai.cleanup.undo.push(Undo {
                row,
                position: 0,
                action: Resolution::Skipped,
            });
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn keep_candidate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(candidate) = self.ai.cleanup.rows.first() else {
            return;
        };
        if !self.account_write(&candidate.message.account_id) {
            return;
        }
        let id = candidate.message.message_id.clone();
        self.run(
            ai_message_keep(AiMessageSummaryRequestDto {
                message_id: id.clone(),
            }),
            move |this, _, _, cx| {
                this.resolve_candidate(&id, Resolution::Kept);
                this.tell(
                    this.text("已保留并反馈重要度", "Kept and shared priority feedback"),
                    false,
                    cx,
                );
            },
            window,
            cx,
        );
    }

    fn resolve_candidate(&mut self, id: &str, action: Resolution) {
        if let Some(position) = self
            .ai
            .cleanup
            .rows
            .iter()
            .position(|row| row.message.message_id == id)
        {
            let row = self.ai.cleanup.rows.remove(position);
            self.ai.cleanup.undo.push(Undo {
                row,
                position,
                action,
            });
        }
    }

    pub(super) fn undo_candidate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.idle() {
            return;
        }
        let Some(undo) = self.ai.cleanup.undo.last() else {
            return;
        };
        if matches!(undo.action, Resolution::Skipped) {
            self.restore_candidate(cx);
            return;
        }
        if !self.account_write(&undo.row.message.account_id) {
            return;
        }
        let id = undo.row.message.message_id.clone();
        match undo.action {
            Resolution::Removed => {
                let target_folder_id = undo.row.message.folder_id.clone();
                self.blocking(
                    move || {
                        message_move(MessageMoveRequestDto {
                            message_id: id,
                            target_folder_id,
                        })
                    },
                    |this, _, _, cx| this.restore_candidate(cx),
                    window,
                    cx,
                );
            }
            Resolution::Kept => self.run(
                ai_message_unkeep(AiMessageSummaryRequestDto { message_id: id }),
                |this, _, _, cx| this.restore_candidate(cx),
                window,
                cx,
            ),
            Resolution::Skipped => {}
        }
    }

    fn restore_candidate(&mut self, cx: &mut Context<Self>) {
        if let Some(undo) = self.ai.cleanup.undo.pop() {
            let state = &mut self.ai.cleanup;
            state
                .receipts
                .retain(|receipt| receipt.id != undo.row.message.message_id);
            if undo.row.importance <= state.threshold
                && state
                    .account
                    .as_ref()
                    .is_none_or(|id| *id == undo.row.message.account_id)
            {
                restore_position(&mut state.rows, undo.position, undo.row);
            }
            self.tell(self.text("已撤销上一项", "Last action undone"), false, cx);
        }
    }

    pub(super) fn delete_one_candidate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(row) = self
            .ai
            .cleanup
            .rows
            .first()
            .filter(|row| self.account_write(&row.message.account_id))
        {
            self.delete_candidates(vec![DeleteTarget::from(row)], window, cx);
        }
    }

    fn confirm_cleanup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let targets: Vec<_> = self
            .ai
            .cleanup
            .rows
            .iter()
            .filter(|row| self.account_write(&row.message.account_id))
            .map(DeleteTarget::from)
            .collect();
        if targets.is_empty() {
            return;
        }
        let threshold = self.ai.cleanup.threshold;
        let account = self
            .ai
            .cleanup
            .account
            .as_deref()
            .and_then(|id| self.snapshot.accounts.iter().find(|a| a.account_id == id))
            .map_or(
                self.text("所有可写账户", "All writable accounts"),
                |account| &account.email,
            );
        let scope = format!(
            "{account} · ≤{threshold}/5 · {} {}",
            targets.len(),
            self.text(
                "封当前候选邮件将移入废纸篓。失败项会留在列表。",
                "listed emails will move to Trash. Failed items stay in the list."
            )
        );
        self.form(
            self.text("确认批量清理", "Confirm bulk cleanup"),
            scope,
            self.text("移至废纸篓", "Move to Trash"),
            vec![],
            move |this, _, w, cx| this.delete_candidates(targets.clone(), w, cx),
            window,
            cx,
        );
    }

    fn delete_candidates(
        &mut self,
        targets: Vec<DeleteTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.writable() {
            return;
        }
        let service = self.service.clone();
        let no_trash = self.text("没有可撤销的废纸篓目标", "No reversible Trash destination");
        self.run(
            async move {
                let mut trash = HashMap::new();
                let mut receipts = Vec::with_capacity(targets.len());
                for item in targets {
                    let destination = if let Some(d) = trash.get(&item.account) {
                        d
                    } else {
                        let d = folder_list(FolderListRequestDto {
                            account_id: item.account.clone(),
                        })
                        .await
                        .map(|folders| {
                            folders
                                .into_iter()
                                .find(|folder| folder.special_use.as_deref() == Some("trash"))
                                .map(|f| f.folder_id)
                        });
                        trash.entry(item.account.clone()).or_insert(d)
                    };
                    let result = match destination {
                        Ok(Some(id)) if *id != item.origin => {
                            let request = MessageMoveRequestDto {
                                message_id: item.id.clone(),
                                target_folder_id: id.clone(),
                            };
                            service
                                .blocking(move || message_move(request))
                                .await
                                .map_err(|error| error.to_string())
                                .and_then(|result| {
                                    result.map(|receipt| receipt.queued_sync_operation_id)
                                })
                        }
                        Ok(_) => Err(no_trash.to_owned()),
                        Err(error) => Err(error.clone()),
                    };
                    receipts.push(Receipt {
                        id: item.id,
                        subject: item.subject,
                        result,
                    });
                }
                Ok(receipts)
            },
            |this, receipts, w, cx| {
                for receipt in &receipts {
                    if receipt.result.is_ok() {
                        this.resolve_candidate(&receipt.id, Resolution::Removed);
                    }
                }
                let successes = receipts
                    .iter()
                    .filter(|receipt| receipt.result.is_ok())
                    .count();
                let failures = receipts.len() - successes;
                this.ai.cleanup.receipts = receipts;
                this.close_dialog(w, cx);
                this.tell(
                    format!(
                        "{} {successes} · {} {failures}",
                        this.text("已移动", "Moved"),
                        this.text("失败", "Failed")
                    ),
                    failures > 0,
                    cx,
                );
            },
            window,
            cx,
        );
    }
}
