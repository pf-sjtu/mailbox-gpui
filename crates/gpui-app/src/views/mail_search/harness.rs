use super::{Overlay, Shell, completions};
use gpui_kit::{Context, Window};
use mailbox_service::{SearchDiagnostic, SearchSort, parse_advanced_search_syntax};

impl Shell {
    pub(crate) fn harness_search_help_focused(&self, w: &Window) -> bool {
        matches!(self.overlay, Some(Overlay::SearchHelp)) && self.search_help_panel.is_focused(w)
    }

    pub(crate) fn harness_search_help_button_focused(&self, w: &Window) -> bool {
        self.overlay.is_none() && self.search_help_button.is_focused(w)
    }

    pub(crate) fn harness_sort_button_focused(&self, w: &Window) -> bool {
        self.sort_button.is_focused(w)
    }

    pub(crate) fn harness_focus_search_help(&self, w: &mut Window, cx: &mut gpui_kit::App) {
        self.search_help_button.focus(w, cx);
    }

    pub(crate) fn harness_search_sort_offers_relevance(&self) -> bool {
        let menu = self.list_sort_menu();
        menu.items.len() == 5
            && menu
                .items
                .last()
                .is_some_and(|item| item.label == self.i18n.text("native.search.sortRelevance"))
    }

    pub(crate) fn harness_filter_boundary_ready(&self, expected: &str) -> bool {
        self.state.messages.len() == 1
            && self.state.messages[0].message_id == expected
            && self.search_total == Some(1)
            && self.next_page.is_none()
    }

    pub(crate) fn harness_boundary_unfiltered_ready(&self) -> bool {
        self.state.messages.len() == 80 && self.search_total == Some(81) && self.next_page.is_some()
    }

    pub(crate) fn harness_legacy_search_ready(&self) -> bool {
        self.search_legacy_fallback && self.harness_sorted_search_ready()
    }

    pub(crate) fn harness_sorted_search_ready(&self) -> bool {
        let rows = &self.state.messages;
        !rows.is_empty()
            && self
                .search_total
                .is_some_and(|count| count >= rows.len() as u64)
            && rows
                .windows(2)
                .all(|pair| pair[0].date_epoch >= pair[1].date_epoch)
    }

    pub(crate) fn harness_search_scene(
        &mut self,
        id: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.layout.narrow = crate::views::Pane::List;
        match id {
            "search-sorted" | "search-sorted-480" => {
                self.search
                    .update(cx, |input, cx| input.set_value("review", w, cx));
                self.submit_search(w, cx);
                true
            }
            "search-filtered" | "search-legacy-sort" => {
                if id == "search-legacy-sort" {
                    self.search_sort = SearchSort::Relevance;
                }
                self.search
                    .update(cx, |input, cx| input.set_value("boundary", w, cx));
                self.submit_search(w, cx);
                true
            }
            "search-advanced" => {
                self.search.update(cx, |input, cx| {
                    input.set_value(
                        r#"subject:"broken is:unread subject:"last" tail" in:Inbox in:"Sent Items" 12:30 OR planning newer_than:7d"#,
                        w,
                        cx,
                    );
                });
                self.open_advanced_search(w, cx);
                self.harness_edit_advanced_field(0, "billing", w, cx);
                self.harness_edit_advanced_field(2, "review", w, cx);
                self.harness_edit_advanced_field(9, r#""Sent Items""#, w, cx);
                self.harness_edit_advanced_field(3, "to:prod is:read", w, cx);
                let search = parse_advanced_search_syntax(&self.search.read(cx).value());
                matches!(self.overlay, Some(Overlay::SearchAdvanced))
                    && search.subject.as_deref() == Some("review")
                    && search.unread == Some(true)
                    && search.to.is_none()
                    && search.text.contains("to:prod")
                    && search.text.contains("is:read")
                    && search.folder_names == ["Sent Items"]
                    && search
                        .diagnostics
                        .contains(&SearchDiagnostic::UnclosedQuote(
                            r#"subject:"broken"#.into(),
                        ))
            }
            "search-positions-incomplete" => {
                let query = r#""retry retry""#;
                self.search
                    .update(cx, |input, cx| input.set_value(query, w, cx));
                self.query.submit(query);
                self.state.messages.clear();
                self.set_search_page_status(Some(0), false, true);
                true
            }
            "search-diagnostic" => {
                self.search.update(cx, |input, cx| {
                    input.set_value("after:2024-13-40 review", w, cx);
                });
                self.submit_search(w, cx);
                self.search.update(cx, |input, cx| {
                    input.set_value("after:2024-13-40 12:\"30 is:unread is:", w, cx);
                });
                let draft = self.search.read(cx).value();
                let parsed = parse_advanced_search_syntax(&draft);
                completions(&draft).len() == 4
                    && parsed.unread == Some(true)
                    && parsed
                        .diagnostics
                        .contains(&SearchDiagnostic::UnclosedQuote("12:\"30".into()))
                    && parsed
                        .diagnostics
                        .contains(&SearchDiagnostic::InvalidDate("after".into()))
            }
            "move-four-batches" => {
                self.move_feedback.example_batches();
                self.harness_move_counts()
                    == [(0, 1, 0, 0), (0, 2, 0, 0), (0, 3, 0, 0), (4, 0, 0, 0)]
            }
            _ => false,
        }
    }
}
