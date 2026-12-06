//! 表单字段类型与原生控件值。
use gpui_kit::{
    App, Entity, Focusable,
    component::{
        date_picker::DatePickerState,
        input::{InputState, TextareaState},
    },
};

pub(in crate::views::workspaces) struct FieldSpec<'a> {
    pub(super) label: &'a str,
    pub(super) value: String,
    pub(super) kind: FieldKind<'a>,
}

pub(super) enum FieldKind<'a> {
    Line,
    Area,
    Choice(&'a [(&'a str, &'a str)]),
    DateTime,
}

impl<'a> FieldSpec<'a> {
    pub(in crate::views::workspaces) fn line(label: &'a str, value: impl Into<String>) -> Self {
        Self {
            label,
            value: value.into(),
            kind: FieldKind::Line,
        }
    }

    pub(in crate::views::workspaces) fn area(label: &'a str, value: impl Into<String>) -> Self {
        Self {
            label,
            value: value.into(),
            kind: FieldKind::Area,
        }
    }

    pub(in crate::views::workspaces) fn choice(
        label: &'a str,
        value: impl Into<String>,
        choices: &'a [(&'a str, &'a str)],
    ) -> Self {
        Self {
            label,
            value: value.into(),
            kind: FieldKind::Choice(choices),
        }
    }

    pub(in crate::views::workspaces) fn date_time(
        label: &'a str,
        value: impl Into<String>,
    ) -> Self {
        Self {
            label,
            value: value.into(),
            kind: FieldKind::DateTime,
        }
    }
}

pub(super) enum Field {
    Line(Entity<InputState>),
    Area(Entity<TextareaState>),
    Choice {
        value: String,
        options: Vec<(String, String)>,
    },
    DateTime(Entity<DatePickerState>),
}

impl Field {
    pub(super) fn read(&self, cx: &App) -> String {
        match self {
            Self::Line(input) => input.read(cx).value().to_string(),
            Self::Area(input) => input.read(cx).value().to_string(),
            Self::Choice { value, .. } => value.clone(),
            Self::DateTime(input) => input
                .read(cx)
                .date_time()
                .format("%Y-%m-%d %H:%M")
                .map_or_else(String::new, |value| value.to_string()),
        }
    }

    pub(super) fn focus(&self, cx: &App) -> Option<gpui_kit::FocusHandle> {
        match self {
            Self::Line(input) => Some(input.focus_handle(cx)),
            Self::Area(input) => Some(input.focus_handle(cx)),
            Self::DateTime(input) => Some(input.focus_handle(cx)),
            Self::Choice { .. } => None,
        }
    }
}
