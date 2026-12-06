//! 字段编辑与工作区确认。

mod fields;

use super::{WorkspacesView, row};
use crate::views::ui;
pub(in crate::views::workspaces) use fields::FieldSpec;
use fields::{Field, FieldKind};
use gpui_kit::{
    App, AppContext, Context, Div, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    StatefulInteractiveElement, Styled, Window,
    component::{
        date_picker::{DatePicker, DatePickerState, DateTime},
        input::{Input, InputState, Textarea, TextareaState},
        time_field::TimePrecision,
    },
    div, px,
};
use std::rc::Rc;

type Submit = Rc<dyn Fn(&mut WorkspacesView, &[String], &mut Window, &mut Context<WorkspacesView>)>;
pub(in crate::views::workspaces) struct Dialog {
    title: String,
    context: String,
    submit_label: &'static str,
    fields: Vec<(String, Field)>,
    submit: Submit,
}

impl Dialog {
    pub(in crate::views::workspaces) fn is_confirmation(&self) -> bool {
        self.fields.is_empty()
    }
    pub(in crate::views::workspaces) fn clear(
        &self,
        window: &mut Window,
        cx: &mut Context<WorkspacesView>,
    ) {
        for (_, field) in &self.fields {
            match field {
                Field::Line(input) => input.update(cx, |input, cx| input.set_value("", window, cx)),
                Field::Area(input) => input.update(cx, |input, cx| input.set_value("", window, cx)),
                Field::DateTime(input) => input.update(cx, |input, cx| {
                    input.set_date_time(DateTime::Single(None), window, cx);
                }),
                Field::Choice { .. } => {}
            }
        }
    }

    pub(in crate::views::workspaces) fn typing(&self, window: &Window, cx: &App) -> bool {
        self.fields.iter().any(|(_, field)| {
            field
                .focus(cx)
                .is_some_and(|focus| focus.is_focused(window))
        })
    }
}

impl WorkspacesView {
    #[expect(
        clippy::too_many_arguments,
        reason = "字段、动作及显式对话文案由各工作区提供"
    )]
    pub(in crate::views::workspaces) fn form(
        &mut self,
        title: impl Into<String>,
        context: impl Into<String>,
        submit_label: &'static str,
        specs: Vec<FieldSpec<'_>>,
        submit: impl Fn(&mut Self, &[String], &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.idle() {
            return;
        }
        let fields: Vec<_> = specs
            .into_iter()
            .map(|spec| {
                let field = match spec.kind {
                    FieldKind::Area => Field::Area(cx.new(|cx| {
                        let mut input = TextareaState::new(window, cx);
                        input.set_value(spec.value, window, cx);
                        input
                    })),
                    FieldKind::Line => Field::Line(cx.new(|cx| {
                        let mut input = InputState::new(window, cx);
                        input.set_value(spec.value, window, cx);
                        input
                    })),
                    FieldKind::Choice(options) => Field::Choice {
                        value: spec.value,
                        options: options
                            .iter()
                            .map(|&(key, title)| (key.to_owned(), title.to_owned()))
                            .collect(),
                    },
                    FieldKind::DateTime => Field::DateTime(cx.new(|cx| {
                        let mut input = DatePickerState::new(window, cx)
                            .date_format("%Y-%m-%d")
                            .time_precision(TimePrecision::Minute);
                        let value = spec.value.parse().ok();
                        input.set_date_time(DateTime::Single(value), window, cx);
                        input
                    })),
                };
                (spec.label.to_owned(), field)
            })
            .collect();
        self.dialog_focus.remember(window, cx);
        self.dialog_scroll = gpui_kit::ScrollHandle::new();
        let initial_focus = fields
            .iter()
            .find_map(|(_, field)| field.focus(cx))
            .unwrap_or_else(|| self.dialog_focus.cancel.clone());
        initial_focus.focus(window, cx);
        self.dialog = Some(Dialog {
            title: title.into(),
            context: context.into(),
            submit_label,
            fields,
            submit: Rc::new(submit),
        });
        self.notice = None;
        cx.notify();
    }

    pub(in crate::views::workspaces) fn close_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dialog.take().is_some() {
            self.dialog_focus.restore(&self.focus, window, cx);
            cx.notify();
        }
    }

    pub(in crate::views::workspaces) fn done(
        &mut self,
        message: impl Into<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_dialog(window, cx);
        self.tell(message, false, cx);
    }

    fn submit_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.idle() {
            return;
        }
        if let Some(dialog) = &self.dialog {
            let values: Vec<_> = dialog
                .fields
                .iter()
                .map(|(_, field)| field.read(cx))
                .collect();
            let submit = Rc::clone(&dialog.submit);
            submit(self, &values, window, cx);
        }
    }

    pub(in crate::views::workspaces) fn render_dialog(
        &self,
        dialog: &Dialog,
        cx: &Context<Self>,
    ) -> Div {
        if dialog.fields.is_empty() {
            return self.render_confirmation(dialog, cx);
        }
        self.card()
            .max_w(px(720.))
            .child(self.heading(dialog.title.clone()))
            .children((!dialog.context.is_empty()).then(|| self.hint(dialog.context.clone())))
            .children(
                dialog
                    .fields
                    .iter()
                    .enumerate()
                    .map(|(index, (label, field))| {
                        let element = match field {
                            Field::Line(input) => gpui_kit::IntoElement::into_any_element(
                                Input::new(input)
                                    .aria_label(label.clone())
                                    .disabled(!self.idle()),
                            ),
                            Field::Area(input) => gpui_kit::IntoElement::into_any_element(
                                Textarea::new(input)
                                    .h(px(136.))
                                    .aria_label(label.clone())
                                    .disabled(!self.idle()),
                            ),
                            Field::DateTime(input) => DatePicker::new(input)
                                .placeholder(self.snapshot.i18n.text("native.b3.chooseDateAndTime"))
                                .cleanable(true)
                                .into_any_element(),
                            Field::Choice { value, options } => {
                                let theme = self.snapshot.theme;
                                ui::segmented(theme)
                                    .id(("workspace-form-options", index))
                                    .role(gpui_kit::Role::RadioGroup)
                                    .aria_label(label.clone())
                                    .children(options.iter().enumerate().map(
                                        |(option, (key, title))| {
                                            let key = key.clone();
                                            let selected = &key == value;
                                            self.on_control(
                                                ui::segment(
                                                    (
                                                        "workspace-form-choice",
                                                        index * options.len() + option,
                                                    ),
                                                    title.clone(),
                                                    selected,
                                                    theme,
                                                ),
                                                self.idle(),
                                                move |this, _, cx| {
                                                    if let Some(dialog) = &mut this.dialog
                                                        && let Some((
                                                            _,
                                                            Field::Choice { value, .. },
                                                        )) = dialog.fields.get_mut(index)
                                                    {
                                                        value.clone_from(&key);
                                                        cx.notify();
                                                    }
                                                },
                                                cx,
                                            )
                                        },
                                    ))
                                    .into_any_element()
                            }
                        };
                        ui::form_row::above(label.clone(), element, None)
                    }),
            )
            .child(
                row()
                    .child(self.button(
                        "workspace-dialog-cancel",
                        self.text("取消", "Cancel"),
                        false,
                        self.idle(),
                        Self::close_dialog,
                        cx,
                    ))
                    .child(self.button(
                        "workspace-dialog-submit",
                        dialog.submit_label,
                        true,
                        self.idle(),
                        Self::submit_dialog,
                        cx,
                    )),
            )
    }

    fn render_confirmation(&self, dialog: &Dialog, cx: &Context<Self>) -> Div {
        let theme = self.snapshot.theme;
        let order = vec![
            self.dialog_focus.cancel.clone(),
            self.dialog_focus.submit.clone(),
            self.dialog_scroll_focus.clone(),
        ];
        let card = self
            .card()
            .max_w(px(560.))
            .w_full()
            .id("workspace-confirmation")
            .role(gpui_kit::Role::Dialog)
            .aria_label(dialog.title.clone())
            .child(self.heading(dialog.title.clone()))
            .child(
                ui::scroll::region(
                    "workspace-confirmation-details",
                    self.snapshot
                        .i18n
                        .text("native.b3.actionScopeScrollForDetails"),
                    &self.dialog_scroll_focus,
                    &self.dialog_scroll,
                    div()
                        .child(self.hint(dialog.context.clone()).whitespace_normal())
                        .children(self.notice_element(cx)),
                    theme,
                )
                .max_h(px(150.)),
            )
            .child(
                ui::confirmation::footer(theme)
                    .child(
                        self.button(
                            "workspace-dialog-cancel",
                            self.text("取消", "Cancel"),
                            false,
                            self.idle(),
                            Self::close_dialog,
                            cx,
                        )
                        .track_focus(&self.dialog_focus.cancel),
                    )
                    .child(
                        self.on_control(
                            ui::confirmation::submit(
                                "workspace-dialog-submit",
                                dialog.submit_label,
                                true,
                                theme,
                            ),
                            self.idle(),
                            Self::submit_dialog,
                            cx,
                        )
                        .track_focus(&self.dialog_focus.submit),
                    ),
            );
        div().child(ui::confirmation::tab_scope(card, order))
    }

    pub(in crate::views::workspaces) fn workspace_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        if self.dialog.is_some() && key.key == "escape" && self.idle() {
            self.close_dialog(window, cx);
            cx.stop_propagation();
        }
    }
}
