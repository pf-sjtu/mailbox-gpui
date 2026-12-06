mod dialog;
use super::{SettingsTab, SettingsView};
use crate::views::{Shell, ui::confirmation};
use gpui_kit::{App, Context, FocusHandle, Window};
use std::collections::{HashMap, HashSet};

pub(in crate::views) type SettingsDestination =
    Box<dyn FnOnce(&mut Shell, &mut Window, &mut Context<Shell>)>;

pub(super) struct LeaveState {
    pending: Option<SettingsDestination>,
    saving: bool,
    focus: confirmation::FocusCycle,
    discard: FocusHandle,
    pub baseline: HashMap<&'static str, String>,
    pub toggled: HashSet<&'static str>,
}

impl LeaveState {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            pending: None,
            saving: false,
            focus: confirmation::FocusCycle::new(cx.focus_handle(), cx.focus_handle()),
            discard: cx.focus_handle(),
            baseline: HashMap::new(),
            toggled: HashSet::new(),
        }
    }
}

pub(super) const FORMS: &[(&str, &[&str])] = &[
    (
        "sync-save",
        &["sync-minutes", "sync-days", "sync-auto", "sync-subscribed"],
    ),
    ("cache-save", &["storage-limit"]),
    (
        "dnd-save",
        &["dnd-start", "dnd-end", "dnd-enabled", "dnd-vip"],
    ),
    (
        "llm-save",
        &[
            "llm-url",
            "llm-model",
            "llm-key",
            "llm-max",
            "llm-temp",
            "llm-timeout",
            "llm-chars",
            "llm-enabled",
            "llm-consent",
        ],
    ),
    (
        "triage-save",
        &[
            "triage-days",
            "triage-body",
            "triage-llm",
            "triage-threshold",
            "triage-auto-body",
            "triage-auto-summary",
        ],
    ),
    (
        "jev-save",
        &[
            "jev-protocol",
            "jev-url",
            "jev-model",
            "jev-emulator",
            "jev-key",
            "jev-timeout",
            "jev-chars",
            "jev-batch",
            "jev-concurrency",
            "jev-limit",
            "jev-interval",
            "jev-enable",
        ],
    ),
    (
        "deid-save",
        &[
            "deid-url",
            "deid-timeout",
            "deid-token",
            "deid-toggle",
            "deid-degraded",
        ],
    ),
    (
        "tempmail-save",
        &["tempmail-worker", "tempmail-domain", "tempmail-secret"],
    ),
    ("lock-save", &["lock-secret", "lock-timeout"]),
];

pub(super) fn uses_inline_save_feedback(key: &str) -> bool {
    key == "signature-save" || !form_fields(key).is_empty()
}

fn form_fields(key: &str) -> &'static [&'static str] {
    FORMS
        .iter()
        .find_map(|(form, fields)| (*form == key).then_some(*fields))
        .unwrap_or(&[])
}

impl SettingsView {
    #[cfg(feature = "ui-harness")]
    pub(super) fn leave_cancel_focused(&self, window: &Window) -> bool {
        self.leave.pending.is_some() && self.leave.focus.cancel.is_focused(window)
    }

    pub(super) fn toggle_edit(&mut self, id: &'static str) {
        if FORMS.iter().any(|(_, fields)| fields.contains(&id)) && !self.leave.toggled.remove(id) {
            self.leave.toggled.insert(id);
        }
    }

    pub(super) fn save_values(&self, key: &str, cx: &App) -> Vec<(&'static str, String)> {
        form_fields(key)
            .iter()
            .copied()
            .filter(|id| self.fields.contains_key(id))
            .map(|id| (id, self.value(id, cx)))
            .collect()
    }

    pub(super) fn form_saved(&mut self, key: &str, values: Vec<(&'static str, String)>, cx: &App) {
        for (id, value) in values {
            if self.fields.contains_key(id) && self.value(id, cx) == value {
                self.leave.baseline.insert(id, value);
            }
        }
        for field in form_fields(key) {
            self.leave.toggled.remove(field);
        }
    }

    fn dirty_forms(&self, cx: &App) -> Vec<&'static str> {
        let groups: &[&str] = match self.active {
            SettingsTab::Sync => &["sync-save"],
            SettingsTab::Notifications => &["dnd-save"],
            SettingsTab::Security => &["lock-save", "cache-save", "deid-save"],
            SettingsTab::Ai => &["llm-save", "triage-save", "jev-save"],
            SettingsTab::TempMail => &["tempmail-save"],
            SettingsTab::Signatures if self.signature_dirty(cx) => return vec!["signature-save"],
            _ => &[],
        };
        groups
            .iter()
            .copied()
            .filter(|key| {
                form_fields(key).iter().any(|id| {
                    self.leave.toggled.contains(id)
                        || (self.fields.contains_key(id)
                            && self.value(id, cx)
                                != self.leave.baseline.get(id).map_or("", String::as_str))
                })
            })
            .collect()
    }

    pub(super) fn change_signature_target(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + Clone + 'static,
    ) {
        let after = change.clone();
        if !self.guard_leave(
            Box::new(move |shell, window, cx| {
                shell
                    .settings_view
                    .update(cx, |view, cx| after(view, window, cx));
            }),
            window,
            cx,
        ) {
            change(self, window, cx);
        }
    }

    pub(in crate::views) fn guard_leave(
        &mut self,
        destination: SettingsDestination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.leave.pending.is_some() {
            return true;
        }
        if self.dirty_forms(cx).is_empty() {
            return false;
        }
        self.leave.pending = Some(destination);
        self.leave.focus.remember(window, cx);
        self.leave.focus.cancel.focus(window, cx);
        cx.notify();
        true
    }

    fn finish_leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave.saving = false;
        self.leave.focus.clear();
        if let Some(destination) = self.leave.pending.take() {
            self.with_shell(window, cx, destination);
        }
        cx.notify();
    }

    fn cancel_leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave.pending = None;
        self.leave.saving = false;
        self.leave
            .focus
            .restore(&self.page_scroll_focus, window, cx);
        cx.notify();
    }

    fn start_save_before_leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave.saving = true;
        self.next_save_before_leave(window, cx);
    }

    fn next_save_before_leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.dirty_forms(cx).first().copied() else {
            self.finish_leave(window, cx);
            return;
        };
        match key {
            "signature-save" => self.save_signature(window, cx),
            "sync-save" => self.save_sync(window, cx),
            "cache-save" => self.save_quota(window, cx),
            "dnd-save" => self.save_dnd(window, cx),
            "llm-save" => self.submit_llm(false, window, cx),
            "triage-save" => self.save_triage(window, cx),
            "jev-save" => self.submit_jev(false, window, cx),
            "deid-save" => self.submit_deid(false, window, cx),
            "tempmail-save" => self.save_tempmail(window, cx),
            "lock-save" => self.save_lock(true, window, cx),
            _ => unreachable!("registered editable form"),
        }
        if !self.busy(key) {
            self.cancel_leave(window, cx);
        }
    }

    pub(super) fn save_completed(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.leave.saving {
            if self.dirty_forms(cx).contains(&key) {
                self.cancel_leave(window, cx);
            } else {
                self.next_save_before_leave(window, cx);
            }
        }
    }

    pub(super) fn save_failed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.leave.saving {
            self.cancel_leave(window, cx);
        }
    }

    fn discard_before_leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.leave.saving {
            return;
        }
        let forms = self.dirty_forms(cx);
        for key in forms {
            for id in form_fields(key) {
                self.clear_field(id, window, cx);
                self.leave.toggled.remove(id);
            }
            match key {
                "signature-save" => self.reset_signature(window, cx),
                "sync-save" | "cache-save" => {
                    self.jobs.remove("sync-load");
                    self.form.sync.pref = None;
                    self.form.sync.cache = None;
                }
                "dnd-save" => {
                    self.jobs.remove("notification-load");
                }
                "llm-save" => {
                    self.jobs.remove("llm-load");
                }
                "triage-save" => {
                    self.jobs.remove("triage-load");
                }
                "jev-save" => {
                    self.jobs.remove("jev-load");
                }
                "deid-save" => {
                    self.jobs.remove("deid-load");
                }
                "tempmail-save" => {
                    self.jobs.remove("tempmail-load");
                }
                "lock-save" => {
                    self.jobs.remove("lock-load");
                }
                _ => {}
            }
        }
        self.finish_leave(window, cx);
    }
}
