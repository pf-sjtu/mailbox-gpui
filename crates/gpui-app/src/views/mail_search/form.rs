use super::{Overlay, Shell, ui};
use gpui_kit::{
    AppContext, Context, Div, Entity, Focusable, ParentElement, Styled, Subscription, Window,
    component::input::{Input, InputEvent, InputState},
    div, px,
};

const FIELDS: [(&str, &str); 11] = [
    ("from", "from"),
    ("to", "to"),
    ("subject", "subject"),
    ("words", "words"),
    ("excluded", "excluded"),
    ("filename", "filename"),
    ("after", "after"),
    ("before", "before"),
    ("account", "account"),
    ("in", "in"),
    ("other", "other"),
];
const OTHER: usize = FIELDS.len() - 1;
const ATTACHMENT: &[&str] = &["", "attachment", "no-attachment"];
const READ: &[&str] = &["", "unread", "read"];
const STAR: &[&str] = &["", "starred", "unstarred"];
const CHOICES: [(&str, &[&str]); 3] = [("has", ATTACHMENT), ("read", READ), ("star", STAR)];

mod parts;
use parts::Parts;

pub(in crate::views) struct AdvancedForm {
    inputs: Vec<Entity<InputState>>,
    parts: Parts,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_advanced_focus_handle(
        &self,
        scroll: bool,
        cx: &gpui_kit::App,
    ) -> Option<gpui_kit::FocusHandle> {
        self.advanced_search.as_ref().map(|form| {
            if scroll {
                self.overlay_scroll_focus.clone()
            } else {
                form.inputs[0].focus_handle(cx)
            }
        })
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_advanced_input_selects_text(&self, cx: &gpui_kit::App) -> bool {
        self.advanced_search.as_ref().is_some_and(|form| {
            let input = form.inputs[0].read(cx);
            let value = input.value();
            !value.is_empty() && input.selected_text() == *value
        })
    }

    #[cfg(feature = "ui-harness")]
    pub(in crate::views) fn harness_edit_advanced_field(
        &mut self,
        index: usize,
        value: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = self
            .advanced_search
            .as_ref()
            .expect("夹具已打开高级搜索")
            .inputs[index]
            .clone();
        field.update(cx, |input, cx| input.set_value(value, w, cx));
        self.sync_advanced_query(w, cx);
    }

    pub(in crate::views) fn open_advanced_search(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let parts = Parts::from_query(&self.search.read(cx).value());
        let mut subscriptions = Vec::new();
        let inputs =
            parts
                .fields
                .iter()
                .map(|value| {
                    let input = cx.new(|cx| {
                        let mut input = InputState::new(w, cx);
                        input.set_value(value.clone(), w, cx);
                        input
                    });
                    subscriptions.push(cx.subscribe_in(&input, w, |this, _, event, w, cx| {
                        match event {
                            InputEvent::Change => this.sync_advanced_query(w, cx),
                            InputEvent::PressEnter { .. } => this.submit_advanced(w, cx),
                            _ => {}
                        }
                    }));
                    input
                })
                .collect::<Vec<_>>();
        self.show_overlay(Overlay::SearchAdvanced, w, cx);
        inputs[0].focus_handle(cx).focus(w, cx);
        self.advanced_search = Some(AdvancedForm {
            inputs,
            parts,
            _subscriptions: subscriptions,
        });
    }

    fn sync_advanced_query(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.advanced_search else {
            return;
        };
        for (value, input) in form.parts.fields.iter_mut().zip(&form.inputs) {
            *value = input.read(cx).value().to_string();
        }
        let value = form.parts.query();
        self.search
            .update(cx, |input, cx| input.set_value(value, w, cx));
        cx.notify();
    }

    fn submit_advanced(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.sync_advanced_query(w, cx);
        self.show_overlay(Overlay::None, w, cx);
        self.submit_search(w, cx);
    }

    fn clear_advanced(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = self.advanced_search.take() {
            for input in &form.inputs {
                input.update(cx, |input, cx| input.set_value("", w, cx));
            }
            self.advanced_search = Some(AdvancedForm {
                parts: Parts::default(),
                ..form
            });
            self.sync_advanced_query(w, cx);
        }
    }

    pub(in crate::views) fn advanced_search_panel(&self, cx: &Context<Self>) -> Div {
        let Some(form) = &self.advanced_search else {
            return div();
        };
        let fields = FIELDS
            .into_iter()
            .zip(&form.inputs)
            .map(|((_, label), input)| {
                let label = self
                    .i18n
                    .get(&format!("native.search.field.{label}"))
                    .unwrap_or("");
                div()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .gap(px(3.))
                    .child(div().text_sm().child(label))
                    .child(Input::new(input).aria_label(label))
            })
            .collect::<Vec<_>>();
        let mut fields = fields.into_iter();
        let rows = std::iter::from_fn(move || {
            let first = fields.next()?;
            let second = fields.next();
            Some(
                div()
                    .flex()
                    .gap(px(10.))
                    .child(first.flex_1())
                    .children(second.map(Styled::flex_1)),
            )
        });
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(8.))
            .children(rows)
            .children(
                CHOICES
                    .into_iter()
                    .enumerate()
                    .map(|(index, (group, choices))| {
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(4.))
                            .child(
                                div().text_sm().child(
                                    self.i18n
                                        .get(&format!("native.search.field.{group}"))
                                        .unwrap_or(""),
                                ),
                            )
                            .children(choices.iter().enumerate().map(|(choice, value)| {
                                let name = if value.is_empty() { "any" } else { value };
                                let label = self
                                    .i18n
                                    .get(&format!("native.search.choice.{name}"))
                                    .unwrap_or("");
                                Self::on_control(
                                    ui::segment(
                                        ("advanced-option", index * 4 + choice),
                                        label,
                                        form.parts.statuses[index] == choice,
                                        self.theme,
                                    ),
                                    move |this, w, cx| {
                                        if let Some(form) = &mut this.advanced_search {
                                            form.parts.statuses[index] = choice;
                                        }
                                        this.sync_advanced_query(w, cx);
                                    },
                                    cx,
                                )
                            }))
                    }),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(6.))
                    .child(self.button(
                        "advanced-clear",
                        self.i18n.text("native.search.clear"),
                        false,
                        Self::clear_advanced,
                        cx,
                    ))
                    .child(self.button(
                        "advanced-submit",
                        self.i18n.text("native.shell.search"),
                        true,
                        Self::submit_advanced,
                        cx,
                    )),
            )
    }
}
