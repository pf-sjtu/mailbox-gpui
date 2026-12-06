mod jobs;
use super::super::ui::{
    feedback::{self, Tone},
    form_row, state_control,
};
use super::SettingsView;
use crate::theme::{FONT_SIZES, RADII, SPACING};
use gpui_kit::{
    AnyElement, App, AppContext, Context, Div, ElementId, Entity, Focusable, IntoElement,
    ParentElement, SharedString, Stateful, Styled, Window,
    component::input::{Input, InputState},
    div,
    prelude::FluentBuilder,
    px, rgb,
};
use mailbox_service::dtos::AppCommandErrorDto;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TaskKind {
    Read,
    Action,
    Save,
}

pub(super) enum Job {
    Running(TaskKind, tokio::task::AbortHandle, uuid::Uuid),
    Done(TaskKind),
    Failed(String),
}

impl Drop for Job {
    fn drop(&mut self) {
        if let Self::Running(_, handle, _) = self {
            handle.abort();
        }
    }
}

pub(super) fn column() -> Div {
    div().flex().flex_col().gap(px(SPACING[4]))
}

pub(super) fn row() -> Div {
    div().flex().flex_wrap().items_center().gap(px(SPACING[2]))
}

pub(super) fn command_error(error: AppCommandErrorDto) -> String {
    error.message
}

impl SettingsView {
    pub(in crate::views) fn preference_saved(
        &mut self,
        key: &'static str,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        let Err(error) = result else {
            self.jobs.insert(key, Job::Done(TaskKind::Save));
            let timer = cx
                .background_executor()
                .timer(std::time::Duration::from_secs(3));
            cx.spawn(async move |weak, cx| {
                timer.await;
                let _ = weak.update(cx, |this, cx| {
                    if matches!(this.jobs.get(key), Some(Job::Done(TaskKind::Save))) {
                        this.jobs.remove(key);
                        cx.notify();
                    }
                });
            })
            .detach();
            cx.notify();
            return;
        };
        self.fail(key, error, cx);
    }

    pub(super) fn hint(&self, text: impl Into<SharedString>) -> Div {
        div()
            .text_size(px(FONT_SIZES[1]))
            .text_color(rgb(self.snapshot.theme.muted))
            .child(text.into())
    }

    pub(super) fn setting_card(
        &self,
        key: &'static str,
        title: &'static str,
        description: &'static str,
        controls: impl IntoElement,
    ) -> Div {
        let theme = self.snapshot.theme;
        let header = row()
            .justify_between()
            .child(div().text_size(px(FONT_SIZES[5])).child(title))
            .when(!super::leave::uses_inline_save_feedback(key), |header| {
                header.child(self.feedback(key))
            });
        div()
            .flex()
            .flex_col()
            .gap(px(SPACING[3]))
            .rounded(px(RADII[2]))
            .bg(rgb(theme.surface_raised))
            .border_1()
            .border_color(rgb(theme.border))
            .p(px(SPACING[5]))
            .child(header)
            .when(!description.is_empty(), |card| {
                card.child(self.hint(description))
            })
            .child(controls)
    }

    pub(super) fn feedback(&self, key: &'static str) -> Div {
        let theme = self.snapshot.theme;
        let (label, color) = match self.jobs.get(key) {
            Some(Job::Running(TaskKind::Save, _, _)) => {
                return feedback::inline(Tone::Info, self.local("保存中…", "Saving…"), theme);
            }
            Some(Job::Running(_, _, _)) => {
                return feedback::inline(Tone::Info, self.local("处理中…", "Working…"), theme);
            }
            Some(Job::Done(TaskKind::Save)) => (self.local("已保存", "Saved"), theme.success),
            Some(Job::Done(TaskKind::Action)) => (self.local("已完成", "Done"), theme.success),
            Some(Job::Failed(error)) => {
                return feedback::inline(
                    Tone::Error,
                    format!("{} · {error}", self.local("重试", "Retry")),
                    theme,
                );
            }
            _ => return div(),
        };
        self.hint(label).text_color(rgb(color))
    }

    pub(super) fn unavailable(&self, load: &'static str, retry: impl IntoElement) -> Div {
        div()
            .child(self.feedback(load))
            .when(matches!(self.jobs.get(load), Some(Job::Failed(_))), |el| {
                el.child(retry)
            })
    }

    pub(super) fn button(
        &self,
        id: impl Into<ElementId>,
        title: impl Into<SharedString>,
        primary: bool,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = id.into();
        let anchor = self.target.filter(|anchor| id == ElementId::from(*anchor));
        let control = if primary {
            super::super::ui::primary(id, title, self.snapshot.theme)
        } else {
            super::super::ui::secondary(id, title, self.snapshot.theme)
        };
        let control = if let Some(anchor) = anchor {
            self.anchor_control(control, anchor, cx)
        } else {
            control
        };
        Self::on_control(control, action, cx)
    }

    pub(super) fn on_control(
        control: Stateful<Div>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let activate = cx.listener(move |this, (), window, cx| {
            if !this.snapshot.locked {
                action(this, window, cx);
                cx.notify();
            }
        });
        super::super::ui::on_activate(control, move |window, cx| activate(&(), window, cx))
    }

    pub(super) fn choice(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        selected: bool,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let choice = state_control::radio_segment(id, label, selected, self.snapshot.theme);
        Self::on_control(choice, action, cx)
    }

    pub(super) fn toggle(
        &self,
        id: &'static str,
        title: &'static str,
        enabled: bool,
        change: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        Self::on_control(
            self.anchor_control(
                state_control::switch(id, title, enabled, self.snapshot.theme),
                id,
                cx,
            ),
            move |this, window, cx| {
                this.toggle_edit(id);
                change(this, window, cx);
            },
            cx,
        )
    }

    pub(super) fn field(
        &mut self,
        id: &'static str,
        title: &'static str,
        masked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let field = self.ensure_field(id, masked, window, cx);
        self.anchor_input(
            form_row::above(title, Input::new(&field).aria_label(title), None),
            id,
            self.input_handle(id, cx),
            cx,
        )
    }

    pub(super) fn field_with_action(
        &mut self,
        id: &'static str,
        title: &'static str,
        action: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let field = self.ensure_field(id, false, window, cx);
        let input = Input::new(&field).aria_label(title);
        #[cfg(feature = "ui-harness")]
        let input = crate::harness::control_target(id, input);
        self.anchor_input(
            form_row::above(title, input, Some(action)),
            id,
            self.input_handle(id, cx),
            cx,
        )
    }

    pub(super) fn set_field(
        &mut self,
        id: &'static str,
        value: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = value.into();
        self.leave.baseline.insert(id, value.clone());
        self.ensure_field(id, false, window, cx)
            .update(cx, |input, cx| input.set_value(value, window, cx));
    }

    fn ensure_field(
        &mut self,
        id: &'static str,
        masked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(field) = self.fields.get(id) {
            return field.clone();
        }
        let field = cx.new(|cx| InputState::new(window, cx).masked(masked));
        self.field_focus
            .insert(id, Self::track_focus(&field.focus_handle(cx), window, cx));
        self.fields.insert(id, field.clone());
        field
    }

    pub(super) fn clear_field(
        &mut self,
        id: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.field_focus.remove(id);
        self.leave.baseline.remove(id);
        if let Some(field) = self.fields.remove(id) {
            field.update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    pub(super) fn value(&self, id: &'static str, cx: &App) -> String {
        self.fields
            .get(id)
            .map_or_else(String::new, |input: &Entity<InputState>| {
                input.read(cx).value().to_string()
            })
    }

    pub(super) fn optional(&self, id: &'static str, cx: &App) -> Option<String> {
        let value = self.value(id, cx);
        (!value.trim().is_empty()).then_some(value)
    }

    pub(super) fn number<T: std::str::FromStr>(
        &mut self,
        id: &'static str,
        key: &'static str,
        cx: &mut Context<Self>,
    ) -> Option<T> {
        if let Ok(value) = self.value(id, cx).trim().parse() {
            return Some(value);
        }
        let message = self.local("请输入有效数字", "Enter a valid number");
        self.fail(key, message, cx);
        None
    }

    pub(super) fn fail(
        &mut self,
        key: &'static str,
        error: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.jobs.insert(key, Job::Failed(error.into()));
        cx.notify();
    }

    pub(super) fn busy(&self, key: &'static str) -> bool {
        matches!(self.jobs.get(key), Some(Job::Running(_, _, _)))
    }

    pub(super) fn with_shell(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut super::Shell, &mut Window, &mut Context<super::Shell>) + 'static,
    ) {
        let shell = self.shell.clone();
        window.defer(cx, move |window, cx| {
            let _ = shell.update(cx, |shell, cx| {
                if !shell.locked {
                    action(shell, window, cx);
                }
            });
        });
    }

    pub(super) fn reload_shell(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.with_shell(window, cx, super::Shell::reload_after_settings_change);
    }
}
