//! 应用锁、敏感状态清理和自动锁活动记录。
use super::{WorkspaceRoute, shell::Shell};
use crate::{html_view::safe_preview, state::MailQuery};
use gpui_kit::{Context, Focusable, Window};
use mailbox_service::{
    dtos::AppLockUnlockRequestDto,
    sync_commands::message_cancel_body,
    system::{app_lock_lock, app_lock_record_activity, app_lock_unlock},
};
use std::time::{Duration, Instant};

impl Shell {
    pub(super) fn record_activity(&mut self, window: &Window, cx: &Context<Self>) {
        if self.locked
            || !self.lock_enabled
            || self
                .last_activity
                .is_some_and(|last| last.elapsed() < Duration::from_secs(10))
        {
            return;
        }
        self.last_activity = Some(Instant::now());
        self.join(
            self.service.blocking(app_lock_record_activity),
            window,
            cx,
            |this, result, window, cx| {
                if result.is_ok_and(|status| status.locked) {
                    this.enter_locked(window, cx);
                }
            },
        );
    }

    pub(super) fn lock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked || !self.lock_enabled {
            return;
        }
        self.enter_locked(window, cx);
        self.join(
            self.service.blocking(app_lock_lock),
            window,
            cx,
            |this, result, _, cx| {
                if let Err(error) = result {
                    this.lock_error = Some(error);
                }
                cx.notify();
            },
        );
    }

    pub(super) fn enter_locked(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.locked = true;
        self.privacy_generation.advance();
        self.list_generation.advance();
        self.reader_generation.advance();
        self.remote_epoch
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        self.preview_epoch
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        self.trusted_senders.clear();
        self.opened_attachments.clear();
        let id = self.reading.take().and_then(|reading| {
            reading.release_images(cx);
            for attachment in reading.attachments {
                if let super::reader_tools::AttachmentState::Saving(id) = attachment.state {
                    drop(self.service.blocking(move || {
                        let _ =
                            mailbox_service::sync_commands::attachment::message_attachment_cancel(
                                id,
                            );
                    }));
                }
            }
            reading.request
        });
        drop(self.service.blocking(move || {
            if let Some(id) = id {
                let _ = message_cancel_body(id);
            }
            let _ = safe_preview::cleanup_safe_previews();
        }));
        self.state.clear_sensitive();
        self.query = MailQuery::default();
        self.overlay = None;
        self.label_catalog.clear();
        self.empty_folder_check = None;
        self.sync_details_scroll.clear();
        self.overlay_focus.clear();
        self.advanced_search = None;
        self.set_search_page_status(None, false, false);
        self.context_menu = None;
        self.pending_row_reply = None;
        #[cfg(feature = "ui-harness")]
        {
            self.reader_clipboard = None;
        }
        gpui_kit::base::TextSelection::clear(window, cx);
        self.agent_confirmation.clear();
        self.feedback = None;
        self.move_feedback = super::move_feedback::MoveFeedback::default();
        self.expanded.clear();
        self.collapsed_folders.clear();
        self.route = WorkspaceRoute::Mail;
        self.next_page = None;
        self.list_error = None;
        self.lock_error = None;
        self.cancel_list_read();
        self.list_cancelled = false;
        self.list_refresh_queued = false;
        self.navigation_pending = false;
        self.refresh_pending = false;
        self.notification_in_flight = false;
        self.working = false;
        self.outbox.clear();
        self.outbox_ui = super::outbox_rules::OutboxUi::default();
        self.clear_composer(window, cx);
        self.settings_view
            .update(cx, |view, cx| view.clear_sensitive(window, cx));
        self.workspaces_view
            .update(cx, |view, cx| view.clear_sensitive(window, cx));
        for input in [&self.search, &self.find, &self.prompt, &self.passphrase] {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.passphrase.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.locked || !self.initialized || self.working {
            return;
        }
        let passphrase = self.passphrase.read(cx).value().to_string();
        if passphrase.is_empty() {
            self.bootstrap(window, cx);
            return;
        }
        self.passphrase
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.working = true;
        self.join(
            self.service
                .blocking(move || app_lock_unlock(AppLockUnlockRequestDto { passphrase })),
            window,
            cx,
            |this, result, window, cx| {
                this.working = false;
                match result {
                    Ok(status) if !status.locked => {
                        this.locked = false;
                        this.lock_error = None;
                        this.focus.focus(window, cx);
                        this.refresh_navigation(window, cx);
                        this.open_notification(window, cx);
                    }
                    Ok(_) => {
                        this.lock_error =
                            Some(this.i18n.text("settings.security.remainsLocked").to_owned());
                    }
                    Err(error) => this.lock_error = Some(error),
                }
                cx.notify();
            },
        );
        cx.notify();
    }
}
