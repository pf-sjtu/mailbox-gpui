use super::{icons::IconName, overlays::Overlay, shell::Shell, ui};
use crate::state::actions_bridge::MailPage;
use gpui_kit::{
    Context, Div, Focusable, InteractiveElement, ParentElement, Styled, component::input::Input,
    div, prelude::FluentBuilder as _, px, rgb,
};
use mailbox_service::{
    SEARCH_OPERATORS, SearchAst, SearchDiagnostic, parse_advanced_search_syntax,
    split_search_tokens,
};
mod form;
mod sort;
pub(super) use form::AdvancedForm;

fn completions(input: &str) -> Vec<String> {
    if input.ends_with(char::is_whitespace) {
        return Vec::new();
    }
    let tokens = split_search_tokens(input);
    let Some(last) = tokens.last().filter(|last| !last.contains('"')) else {
        return Vec::new();
    };
    let last = last.to_ascii_lowercase();
    if let Some((key, value)) = last.split_once(':') {
        SEARCH_OPERATORS
            .iter()
            .find(|op| op.key == key)
            .into_iter()
            .flat_map(|op| op.values)
            .filter(|option| option.starts_with(value) && **option != value)
            .map(|option| format!("{key}:{option}"))
            .collect()
    } else {
        SEARCH_OPERATORS
            .iter()
            .filter(|op| op.group != "keyword" && op.key.starts_with(&last))
            .map(|op| format!("{}:", op.key))
            .take(5)
            .collect()
    }
}

fn search_warnings(draft: &str, completing: bool) -> Vec<SearchDiagnostic> {
    let mut warnings = parse_advanced_search_syntax(draft).diagnostics;
    if completing
        && let Some(token) = split_search_tokens(draft).pop()
        && let Some(active) = parse_advanced_search_syntax(&token).diagnostics.pop()
        && let Some(index) = warnings.iter().rposition(|warning| *warning == active)
    {
        warnings.remove(index);
    }
    warnings
}

impl Shell {
    pub(super) fn record_search_page_status(&mut self, page: &MailPage) {
        if let Some(total) = page.total {
            self.set_search_page_status(
                Some(total),
                page.legacy_fallback,
                page.positions_incomplete,
            );
        }
    }

    pub(super) fn set_search_page_status(
        &mut self,
        total: Option<u64>,
        legacy_fallback: bool,
        positions_incomplete: bool,
    ) {
        self.search_total = total;
        self.search_legacy_fallback = legacy_fallback;
        self.search_positions_incomplete = positions_incomplete;
    }

    pub(super) fn search_input(
        &self,
        has_draft: bool,
        cx: &Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        let label = self
            .i18n
            .text(if self.query.scope == crate::state::MailScope::Outbox {
                "outbox.search"
            } else {
                "native.shell.search"
            });
        let help = self
            .icon_button(
                "search-syntax",
                self.i18n.text("native.search.help"),
                IconName::Info,
                |this, w, cx| this.show_overlay(Overlay::SearchHelp, w, cx),
                cx,
            )
            .track_focus(&self.search_help_button);
        let advanced = self.icon_button(
            "search-advanced",
            self.i18n.text("native.search.advanced"),
            IconName::ListFilter,
            Self::open_advanced_search,
            cx,
        );
        Input::new(&self.search)
            .aria_label(label)
            .prefix(
                self.icon_button(
                    "submit-search",
                    label,
                    IconName::Search,
                    Self::submit_search,
                    cx,
                )
                .size(px(20.)),
            )
            .suffix(
                div()
                    .flex()
                    .items_center()
                    .when(self.query.scope != crate::state::MailScope::Outbox, |row| {
                        row.child(help).child(advanced)
                    })
                    .when(has_draft, |row| {
                        row.child(self.icon_button(
                            "clear-search",
                            self.i18n.text("native.ui.clearSearch"),
                            IconName::X,
                            |this, w, cx| {
                                let mut query = this.query.clone();
                                query.submit("");
                                if matches!(query.scope, crate::state::MailScope::Saved(_)) {
                                    query.scope = crate::state::MailScope::Inbox;
                                }
                                this.set_query(query, w, cx);
                            },
                            cx,
                        ))
                    }),
            )
    }

    pub(super) fn search_controls(&self, cx: &Context<Self>) -> Div {
        let draft = self.search.read(cx).value();
        let input = self.search_input(!draft.is_empty(), cx);
        let suggestions = completions(&draft);
        let warnings = search_warnings(
            &draft,
            !suggestions.is_empty() && self.query.search_text() != Some(draft.as_ref()),
        );
        let more_warnings = warnings.len().saturating_sub(3);
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(input)
            .when(!suggestions.is_empty(), |box_| {
                box_.child(div().flex().flex_wrap().gap(px(4.)).children(
                    suggestions.into_iter().enumerate().map(|(index, value)| {
                        let display = value.clone();
                        Self::on_control(
                            ui::secondary(("search-completion", index), display, self.theme),
                            move |this, w, cx| {
                                let draft = this.search.read(cx).value();
                                let text = SearchAst::complete(&draft, &value).serialize();
                                this.search
                                    .update(cx, |input, cx| input.set_value(text, w, cx));
                                this.search.focus_handle(cx).focus(w, cx);
                                if !value.ends_with(':') {
                                    this.submit_search(w, cx);
                                }
                            },
                            cx,
                        )
                    }),
                ))
            })
            .children(warnings.into_iter().take(3).map(|diagnostic| {
                let (key, operator) = match diagnostic {
                    SearchDiagnostic::UnknownOperator(op) => ("native.search.unknownOperator", op),
                    SearchDiagnostic::InvalidDate(op) => ("native.search.badDate", op),
                    SearchDiagnostic::InvalidValue(op) => ("native.search.badValue", op),
                    SearchDiagnostic::UnclosedQuote(op) => ("native.search.unclosedQuote", op),
                };
                div()
                    .text_sm()
                    .text_color(rgb(self.theme.danger))
                    .whitespace_normal()
                    .child(self.i18n.text(key).replace("{operator}", &operator))
            }))
            .when(more_warnings > 0, |body| {
                body.child(
                    div().text_sm().child(
                        self.i18n
                            .text("native.search.moreDiagnostics")
                            .replace("{count}", &more_warnings.to_string()),
                    ),
                )
            })
    }

    pub(super) fn search_help(&self, cx: &Context<Self>) -> Div {
        div().child(
            div()
                .id("search-help-body")
                .track_focus(&self.search_help_panel)
                .flex()
                .flex_col()
                .gap(px(8.))
                .children(
                    ["keyword", "people", "content", "status", "time", "scope"]
                        .into_iter()
                        .map(|group| {
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(3.))
                                .child(
                                    div().font_weight(gpui_kit::FontWeight::SEMIBOLD).child(
                                        self.i18n
                                            .get(&format!("native.search.group.{group}"))
                                            .unwrap_or(""),
                                    ),
                                )
                                .children(
                                    SEARCH_OPERATORS.iter().filter(|op| op.group == group).map(
                                        |op| {
                                            div()
                                                .flex()
                                                .flex_wrap()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(3.))
                                                .child(
                                                    div().text_sm().child(
                                                        self.i18n
                                                            .get(&format!(
                                                                "native.search.operator.{}",
                                                                op.key
                                                            ))
                                                            .unwrap_or(""),
                                                    ),
                                                )
                                                .child(Self::on_control(
                                                    ui::secondary(op.key, op.example, self.theme),
                                                    move |this, w, cx| {
                                                        let draft = this.search.read(cx).value();
                                                        let mut ast = SearchAst::parse(&draft);
                                                        ast.tokens.extend(
                                                            SearchAst::parse(op.example).tokens,
                                                        );
                                                        let query = ast.serialize();
                                                        this.show_overlay(Overlay::None, w, cx);
                                                        this.search.update(cx, |input, cx| {
                                                            input.set_value(query, w, cx);
                                                        });
                                                        this.submit_search(w, cx);
                                                    },
                                                    cx,
                                                ))
                                                .when(!op.values.is_empty(), |row| {
                                                    row.child(
                                                        div()
                                                            .w_full()
                                                            .text_sm()
                                                            .text_color(rgb(self.theme.muted))
                                                            .child(
                                                                op.values
                                                                    .iter()
                                                                    .map(|value| {
                                                                        format!(
                                                                            "{}:{value}",
                                                                            op.key
                                                                        )
                                                                    })
                                                                    .collect::<Vec<_>>()
                                                                    .join(" · "),
                                                            ),
                                                    )
                                                })
                                        },
                                    ),
                                )
                        }),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(self.theme.muted))
                        .child(self.i18n.text("native.search.quoteSyntax")),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(self.theme.muted))
                        .child(self.i18n.text("native.search.folderScopeDetail")),
                ),
        )
    }
}

#[cfg(feature = "ui-harness")]
mod harness;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_examples_and_status_completions_share_the_parser() {
        for operator in SEARCH_OPERATORS {
            assert!(
                parse_advanced_search_syntax(operator.example)
                    .diagnostics
                    .is_empty(),
                "{}",
                operator.key
            );
        }
        assert_eq!(
            completions("alpha IS:"),
            ["is:unread", "is:read", "is:starred", "is:unstarred"]
        );
        assert_eq!(completions("alpha af"), ["after:"]);
    }
}
