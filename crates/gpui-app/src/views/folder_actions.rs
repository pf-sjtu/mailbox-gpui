//! 文件夹与发件箱操作，保持服务端能力约束。

use super::{overlays::Overlay, shell::Shell, tr};
use gpui_kit::{Context, Window};
use mailbox_service::{
    dtos::{
        ComposeCancelScheduledRequestDto, FolderCreateRequestDto, FolderDeleteRequestDto,
        FolderRenameRequestDto,
    },
    folder::{folder_create, folder_delete, folder_rename},
    message::{
        EmptyFolderOutcome, EmptyFolderPlan, MarkAllReadRequestDto, compose_cancel_scheduled,
        messages_empty_folder, messages_mark_all_read, messages_prepare_empty_folder,
    },
};

impl Shell {
    pub(super) fn set_empty_role(
        &self,
        id: String,
        role: Option<mailbox_core::SpecialUse>,
        window: &Window,
        cx: &Context<Self>,
    ) {
        self.task(
            mailbox_service::folder::folder_set_empty_role(id, role),
            window,
            cx,
            |this, result, window, cx| match result {
                Ok(()) => this.refresh_navigation(window, cx),
                Err(error) => {
                    let detail = if error == "EMPTY_ROLE_SYNC_REQUIRED" {
                        this.i18n
                            .text("native.folder.emptyRoleSyncRequired")
                            .to_owned()
                    } else {
                        error
                    };
                    this.report(detail, cx);
                }
            },
        );
    }

    pub(super) fn confirm_empty_folder(
        &mut self,
        id: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let retry = matches!(&self.overlay, Some(Overlay::FolderEmpty(target, plan)) if target == &id && plan.confirmed_count().is_none());
        if self.empty_folder_check.is_some() || (self.overlay.is_some() && !retry) {
            return;
        }
        let token = uuid::Uuid::new_v4();
        self.empty_folder_check = Some(token);
        cx.notify();
        let target = id.clone();
        let trigger = window.focused(cx);
        self.task(
            async move { messages_prepare_empty_folder(&target).await },
            window,
            cx,
            move |this, result, window, cx| {
                if this.empty_folder_check != Some(token) {
                    return;
                }
                this.empty_folder_check = None;
                cx.notify();
                match result {
                    Ok(plan) if retry => {
                        if plan.confirmed_count().is_some() {
                            this.overlay_focus.cancel.focus(window, cx);
                        }
                        this.overlay = Some(Overlay::FolderEmpty(id, plan));
                    }
                    Ok(plan) if !this.locked && this.overlay.is_none() => {
                        this.show_overlay(Overlay::FolderEmpty(id, plan), window, cx);
                        this.overlay_focus.remember_trigger(trigger);
                    }
                    Ok(_) => {}
                    Err(error) => {
                        if retry {
                            this.show_overlay(Overlay::None, window, cx);
                        }
                        this.set_feedback(
                            this.i18n.text("native.folder.emptyFailure").to_owned(),
                            vec![error],
                            Vec::new(),
                            window,
                            cx,
                        );
                    }
                }
            },
        );
    }

    pub(super) fn empty_folder(
        &mut self,
        folder_id: String,
        plan: EmptyFolderPlan,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (path, account_id) = plan.target();
        let account_name = self
            .state
            .accounts
            .iter()
            .find(|account| account.account_id == account_id.to_string())
            .map_or("", |account| account.display_name.as_str());
        let target = format!("{account_name} / {}", mailbox_core::decode_imap_utf7(path));
        self.report(
            format!(
                "{} · {target}",
                self.i18n.text("native.folder.emptyProgress")
            ),
            cx,
        );
        self.task(
            messages_empty_folder(plan),
            window,
            cx,
            move |this, result, window, cx| {
                this.present_empty_outcome(folder_id, &target, result, window, cx);
                this.refresh_navigation(window, cx);
            },
        );
    }

    pub(crate) fn present_empty_outcome(
        &mut self,
        folder_id: String,
        target: &str,
        result: Result<EmptyFolderOutcome, String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let mut details = Vec::new();
        let mut retry = false;
        let status = match result {
            Ok(EmptyFolderOutcome::Server) => self.i18n.text("native.folder.emptyDone").to_owned(),
            Ok(EmptyFolderOutcome::ServerCachePending(reason)) => {
                details.push(reason);
                self.i18n.text("native.folder.emptyCachePending").to_owned()
            }
            Ok(EmptyFolderOutcome::Local(count)) => format!(
                "{} · {count}",
                self.i18n.text("native.folder.emptyLocalDone")
            ),
            Ok(EmptyFolderOutcome::MarkedDeleted { detail, sync_error }) => {
                details.push(detail);
                retry = true;
                let mut status = self
                    .i18n
                    .text("native.folder.emptyMarkedDeleted")
                    .to_owned();
                if let Some(error) = sync_error {
                    details.push(error);
                    status.push(' ');
                    status.push_str(self.i18n.text("native.folder.emptySyncFailed"));
                } else {
                    status.push(' ');
                    status.push_str(self.i18n.text("native.folder.emptyMarkedSync"));
                }
                status
            }
            Ok(EmptyFolderOutcome::NeedsVerification { detail, sync_error }) => {
                details.push(detail);
                retry = true;
                let key = if let Some(error) = sync_error {
                    details.push(error);
                    "native.folder.emptySyncFailed"
                } else {
                    "native.folder.emptyMarkedSync"
                };
                format!(
                    "{} · {}",
                    self.i18n.text("native.folder.emptyVerify"),
                    self.i18n.text(key)
                )
            }
            Err(reason) if reason.contains("EMPTY_FOLDER_COUNT_CHANGED") => {
                retry = true;
                self.i18n.text("native.b5a.emptyCountChanged").to_owned()
            }
            Err(reason) => {
                if [
                    "IMAP_EMPTY_IDENTITY_CHANGED",
                    "IMAP_EMPTY_ROLE_CHANGED",
                    "EWS_EMPTY_IDENTITY_CHANGED",
                ]
                .iter()
                .any(|code| reason.contains(code))
                {
                    details.push(self.i18n.text("native.folder.emptyRoleChanged").to_owned());
                } else {
                    details.push(reason);
                }
                self.i18n.text("native.folder.emptyFailure").to_owned()
            }
        };
        self.set_feedback(
            format!("{status} · {target}"),
            details,
            Vec::new(),
            window,
            cx,
        );
        if retry && let Some(feedback) = self.feedback.as_mut() {
            feedback.retry_empty = Some(folder_id);
        }
    }

    pub(super) fn mark_empty_sync_started(
        &mut self,
        progress: &mailbox_service::sync_commands::SyncProgressEventDto,
    ) {
        let Some(feedback) = &mut self.feedback else {
            return;
        };
        if progress.phase == "folder"
            && self
                .state
                .folders
                .get(&progress.account_id)
                .is_some_and(|folders| {
                    folders.iter().any(|folder| {
                        feedback.retry_empty.as_deref() == Some(&folder.folder_id)
                            && progress.folder_name.as_deref() == Some(&folder.name)
                    })
                })
        {
            feedback.text = feedback.text.replace(
                self.i18n.text("native.folder.emptyMarkedSync"),
                self.i18n.text("native.folder.emptySyncStarted"),
            );
        }
    }

    pub(super) fn mark_folder_read(&self, id: String, window: &Window, cx: &mut Context<Self>) {
        self.join(
            self.service.blocking(move || {
                messages_mark_all_read(MarkAllReadRequestDto {
                    folder_id: Some(id),
                    account_id: None,
                })
            }),
            window,
            cx,
            |this, result, window, cx| {
                let text = result.map_or_else(
                    |error| error,
                    |report| {
                        format!(
                            "{} · {} / {}",
                            tr(this.i18n, "已标已读", "Marked read"),
                            report.marked,
                            report.requested
                        )
                    },
                );
                this.report(text, cx);
                this.refresh_navigation(window, cx);
            },
        );
    }

    pub(super) fn create_folder(
        &self,
        account: String,
        parent: Option<&str>,
        name: String,
        window: &Window,
        cx: &Context<Self>,
    ) {
        if !self.writable() {
            return;
        }
        let folders = self
            .state
            .folders
            .get(&account)
            .map_or(&[][..], Vec::as_slice);
        let parent_folder =
            parent.and_then(|id| folders.iter().find(|folder| folder.folder_id == id));
        if parent.is_some() && parent_folder.is_none() {
            return;
        }
        let request = FolderCreateRequestDto {
            account_id: account,
            parent_path: parent_folder.map_or_else(String::new, |folder| folder.path.clone()),
            name,
            separator: String::new(),
            special_use: None,
            local_only: false,
        };
        self.join(
            self.service.blocking(move || folder_create(request)),
            window,
            cx,
            |this, result, window, cx| {
                this.report(
                    result.map_or_else(
                        |error| super::drag_rules::folder_error(this.i18n, error),
                        |_| tr(this.i18n, "文件夹已新建", "Folder created").to_owned(),
                    ),
                    cx,
                );
                this.refresh_navigation(window, cx);
            },
        );
    }

    pub(super) fn folder_action(
        &self,
        action: &'static str,
        id: String,
        text: String,
        window: &Window,
        cx: &Context<Self>,
    ) {
        if !self.writable() {
            return;
        }
        self.join(
            self.service.blocking(move || match action {
                "rename" => folder_rename(FolderRenameRequestDto {
                    folder_id: id,
                    new_name: text,
                    separator: String::new(),
                }),
                _ => folder_delete(FolderDeleteRequestDto { folder_id: id }),
            }),
            window,
            cx,
            |this, result, window, cx| {
                match result {
                    Ok(_) => this.report(
                        tr(this.i18n, "文件夹已更新", "Folder updated").to_owned(),
                        cx,
                    ),
                    Err(error) => {
                        this.report(super::drag_rules::folder_error(this.i18n, error), cx);
                    }
                }
                this.refresh_navigation(window, cx);
            },
        );
    }

    pub(super) fn cancel_scheduled(&self, id: String, window: &Window, cx: &mut Context<Self>) {
        if !self.writable() {
            return;
        }
        self.join(
            self.service.blocking(move || {
                compose_cancel_scheduled(ComposeCancelScheduledRequestDto {
                    scheduled_send_id: id,
                })
            }),
            window,
            cx,
            |this, result, w, cx| {
                this.report(
                    result.map_or_else(
                        |error| error,
                        |_| tr(this.i18n, "已取消定时发送", "Scheduled send cancelled").to_owned(),
                    ),
                    cx,
                );
                this.refresh_outbox(w, cx);
            },
        );
    }
}
