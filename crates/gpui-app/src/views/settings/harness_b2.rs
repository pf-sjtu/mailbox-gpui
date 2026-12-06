use super::{
    SettingsView,
    ai_status::{ModelAccess, RedactionStatus},
    widgets::Job,
};
use crate::views::{Shell, WorkspaceRoute};
use gpui_kit::{App, Context, Focusable, ScrollHandle, Window, px};

fn item_in_view(scroll: &ScrollHandle, index: usize) -> bool {
    let viewport = scroll.bounds();
    let offset = scroll.offset().y;
    scroll.bounds_for_item(index).is_some_and(|item| {
        item.top() + offset >= viewport.top() - px(1.)
            && item.bottom() + offset <= viewport.bottom() + px(1.)
    })
}

impl SettingsView {
    pub(super) fn harness_quota_focused(&self, window: &Window, cx: &App) -> bool {
        self.target.is_none()
            && self.page_scroll.offset().y < gpui_kit::px(0.)
            && self
                .fields
                .get("storage-limit")
                .is_some_and(|input| input.focus_handle(cx).is_focused(window))
    }
}

impl Shell {
    pub(crate) fn harness_b2_ai_status(&self, step: u8, cx: &mut Context<Self>) -> bool {
        let cases = [
            (None, None, None),
            (Some(ModelAccess::Disabled), Some(false), None),
            (
                Some(ModelAccess::ConsentRequired),
                Some(true),
                Some((true, None)),
            ),
            (
                Some(ModelAccess::ModelRequired),
                Some(true),
                Some((true, Some(true))),
            ),
            (Some(ModelAccess::CredentialRequired), Some(true), None),
            (Some(ModelAccess::Allowed), None, None),
            (Some(ModelAccess::Allowed), Some(false), Some((false, None))),
            (
                Some(ModelAccess::Allowed),
                Some(true),
                Some((true, Some(false))),
            ),
            (
                Some(ModelAccess::Allowed),
                Some(true),
                Some((true, Some(true))),
            ),
        ];
        let Some((access, jev, redaction)) = cases.into_iter().nth(usize::from(step)) else {
            return true;
        };
        self.settings_view.update(cx, |view, cx| {
            view.form.ai.saved_llm = access;
            view.form.ai.saved_consent = step >= 3;
            view.form.jev.saved_enabled = jev;
            view.form.deid.saved =
                redaction.map(|(enabled, reachable)| RedactionStatus { enabled, reachable });
            assert_eq!(view.outbound_block().is_none(), step >= 5);
            cx.notify();
        });
        false
    }

    pub(crate) fn harness_b2_signature_persist(
        &self,
        stage: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (u8, bool) {
        self.settings_view.update(cx, |view, cx| {
            view.harness_signature_persist(stage, window, cx)
        })
    }

    pub(crate) fn harness_b2_anchor_focused(&self, id: &str, window: &Window, cx: &App) -> bool {
        let Some(entry) = super::search::SETTINGS.iter().find(|entry| entry.id == id) else {
            return false;
        };
        let view = self.settings_view.read(cx);
        view.target.is_none()
            && (view.anchors[entry.anchor].is_focused(window)
                || view
                    .fields
                    .get(entry.anchor)
                    .is_some_and(|input| input.focus_handle(cx).is_focused(window))
                || (entry.anchor == "signature-body"
                    && view.signature_body.focus_handle(cx).is_focused(window)))
    }

    pub(crate) fn harness_b2_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_view.update(cx, |view, cx| {
            view.search.focus_handle(cx).focus(window, cx);
            view.search
                .update(cx, |input, cx| input.set_value("正文配额", window, cx));
            cx.notify();
        });
    }

    pub(crate) fn harness_b2_quota_is_focused(&self, window: &Window, cx: &App) -> bool {
        self.settings_view
            .read(cx)
            .harness_quota_focused(window, cx)
    }

    pub(crate) fn harness_b2_quota_layout(
        &self,
        window: &Window,
        cx: &App,
    ) -> (
        bool,
        bool,
        gpui_kit::Bounds<gpui_kit::Pixels>,
        gpui_kit::Pixels,
    ) {
        let view = self.settings_view.read(cx);
        (
            view.target.is_some(),
            view.fields
                .get("storage-limit")
                .is_some_and(|input| input.focus_handle(cx).is_focused(window)),
            view.page_scroll.bounds(),
            view.page_scroll.offset().y,
        )
    }

    pub(crate) fn harness_b2_edit_signature(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.harness_b2_signature_draft(None, window, cx)
    }

    pub(crate) fn harness_b2_signature_draft(
        &mut self,
        name: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let ready = self.settings_view.update(cx, |view, cx| {
            if !matches!(view.jobs.get("signatures-load"), Some(Job::Done(_))) {
                return false;
            }
            if let Some(name) = name
                && let Some(field) = view.fields.get("signature-name")
            {
                field.update(cx, |input, cx| input.set_value(name.to_owned(), window, cx));
            }
            view.signature_body
                .update(cx, |input, cx| input.set_value("合成签名草稿", window, cx));
            view.signature_body.focus_handle(cx).focus(window, cx);
            true
        });
        if ready {
            self.navigate(WorkspaceRoute::SettingsHome, window, cx);
        }
        ready
    }

    pub(crate) fn harness_b2_signature_result(&self, name: Option<&str>, cx: &App) -> bool {
        let view = self.settings_view.read(cx);
        !view.signature_dirty(cx)
            && name.is_none_or(|name| {
                matches!(view.jobs.get("signature-save"), Some(Job::Done(_)))
                    && view.value("signature-name", cx) == name
            })
    }

    pub(crate) fn harness_b2_cancel_focused(&self, window: &Window, cx: &App) -> bool {
        self.settings_view.read(cx).leave_cancel_focused(window)
    }

    pub(crate) fn harness_b2_signature_focused(&self, window: &Window, cx: &App) -> bool {
        self.settings_view
            .read(cx)
            .signature_body
            .focus_handle(cx)
            .is_focused(window)
    }

    pub(crate) fn harness_b2_tool_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tool_focus[0].focus(window, cx);
    }

    pub(crate) fn harness_b2_tool_item(&self, last: bool, window: &Window) -> bool {
        let index = if last { self.tool_focus.len() - 1 } else { 0 };
        self.tool_focus[index].is_focused(window) && item_in_view(&self.tool_scroll, index)
    }

    pub(crate) fn harness_b2_directory_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.settings_view.read(cx).category_focus[0].clone();
        focus.focus(window, cx);
    }

    pub(crate) fn harness_b2_directory_item(&self, last: bool, window: &Window, cx: &App) -> bool {
        let view = self.settings_view.read(cx);
        let index = if last {
            view.category_focus.len() - 1
        } else {
            0
        };
        view.category_focus[index].is_focused(window) && item_in_view(&view.directory_scroll, index)
    }

    pub(crate) fn harness_b2_pinned(&self) -> Option<WorkspaceRoute> {
        self.pinned_tool
    }
    pub(crate) fn harness_b2_open_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let account = self.state.accounts[1].account_id.clone();
        self.open_account_setting(&account, window, cx);
    }

    pub(crate) fn harness_b2_profile_matches(&self, window: &Window, cx: &App) -> bool {
        let view = self.settings_view.read(cx);
        view.scoped_account.as_ref() == Some(&self.state.accounts[1].account_id)
            && view.anchors["account-details"].is_focused(window)
    }

    pub(crate) fn harness_b2_prepare_identity(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let account = self.state.accounts[1].account_id.clone();
        self.open_scoped_setting(
            "settings.accounts.signature",
            Some(account),
            None,
            window,
            cx,
        );
    }

    pub(crate) fn harness_b2_follow_compose_identity(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let view = self.settings_view.read(cx);
        if !view.signature_body.focus_handle(cx).is_focused(window) {
            return false;
        }
        let Some(identity) = view.harness_current_identity().map(str::to_owned) else {
            return false;
        };
        self.composer.account = Some(self.state.accounts[1].account_id.clone());
        self.composer.identity = Some(identity);
        self.open_compose_identity_setting(window, cx);
        true
    }

    pub(crate) fn harness_b2_compose_identity_matches(&self, window: &Window, cx: &App) -> bool {
        let view = self.settings_view.read(cx);
        view.scoped_account == self.composer.account
            && view.scoped_identity == self.composer.identity
            && view.harness_current_identity() == self.composer.identity.as_deref()
            && view.signature_body.focus_handle(cx).is_focused(window)
    }

    pub(crate) fn harness_b2_follow_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_sync_preferences(window, cx);
    }

    pub(crate) fn harness_b2_sync_matches(&self, window: &Window, cx: &App) -> bool {
        self.settings_view.read(cx).anchors["sync-auto"].is_focused(window)
    }
}
