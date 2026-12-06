use crate::{
    theme::{FONT_SIZES, SPACING},
    views::{
        icons::{IconName, icon},
        message_list::categories::label_width,
        shell::Shell,
        shell_data::Refresh,
        ui,
    },
};
use gpui_kit::{
    Bounds, Context, Div, InteractiveElement, ParentElement, Pixels, Stateful, Styled, Window,
    canvas, div, prelude::FluentBuilder as _, px, rgb,
};
use mailbox_service::{SearchSort, parse_advanced_search_syntax};
use std::{cell::Cell, rc::Rc};

const SORT_ICON_SIZE: f32 = 14.;
const SORT_ICON_TARGET: f32 = 28.;
const SORT_LABEL_MIN_WIDTH: f32 = 320.;

const SORTS: [SearchSort; 5] = [
    SearchSort::CreatedDesc,
    SearchSort::CreatedAsc,
    SearchSort::Sender,
    SearchSort::Subject,
    SearchSort::Relevance,
];

fn sort_label(sort: SearchSort) -> &'static str {
    match sort {
        SearchSort::CreatedDesc => "native.search.sortNewest",
        SearchSort::CreatedAsc => "native.search.sortOldest",
        SearchSort::Sender => "native.search.sortSender",
        SearchSort::Subject => "native.search.sortSubject",
        SearchSort::Relevance => "native.search.sortRelevance",
    }
}

fn sort_short_label(sort: SearchSort) -> &'static str {
    match sort {
        SearchSort::CreatedDesc => "native.search.sortShortNewest",
        SearchSort::CreatedAsc => "native.search.sortShortOldest",
        SearchSort::Sender => "native.search.sortShortSender",
        SearchSort::Subject => "native.search.sortShortSubject",
        SearchSort::Relevance => "native.search.sortShortRelevance",
    }
}

impl Shell {
    pub(in crate::views) fn current_list_sort(&self) -> SearchSort {
        match self.query.search_text() {
            None => self.folder_sort,
            Some(_) if self.search_sort == SearchSort::Relevance && !self.can_rank_search() => {
                SearchSort::CreatedDesc
            }
            Some(_) => self.search_sort,
        }
    }

    fn can_rank_search(&self) -> bool {
        self.query.search_text().is_some_and(|text| {
            let mut query = parse_advanced_search_syntax(text);
            query.sort = SearchSort::Relevance;
            query.ranked_by_relevance()
        })
    }

    fn displayed_list_sort(&self) -> SearchSort {
        let current = self.current_list_sort();
        if self.search_legacy_fallback && current == SearchSort::Relevance {
            SearchSort::CreatedDesc
        } else {
            current
        }
    }

    pub(in crate::views) fn list_sort_button(
        &self,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> (Stateful<Div>, f32) {
        let current = self.current_list_sort();
        let displayed = self.displayed_list_sort();
        let outbox = self.query.scope == crate::state::MailScope::Outbox;
        let outbox_sort = self.outbox_ui.sort;
        let label = self.i18n.text(if outbox {
            outbox_sort.short_label()
        } else {
            sort_short_label(displayed)
        });
        let full_label = self.i18n.text(if outbox {
            outbox_sort.label()
        } else if displayed == current {
            sort_label(displayed)
        } else {
            "native.search.sortLegacyDate"
        });
        let title = self
            .i18n
            .text("native.search.sortCurrent")
            .replace("{sort}", full_label);
        let show_label = width >= SORT_LABEL_MIN_WIDTH && window.viewport_size().width > px(480.);
        let reserved = if show_label {
            SORT_ICON_TARGET
                + SPACING[1]
                + label_width(window, label, self.theme.muted, FONT_SIZES[1]).ceil()
        } else {
            SORT_ICON_TARGET
        };
        let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let place = Rc::clone(&bounds);
        let control = ui::tooltip(
            ui::chip_base("mail-list-sort", self.theme)
                .track_focus(&self.sort_button)
                .w(px(reserved))
                .flex_shrink_0()
                .relative()
                .child(icon(
                    IconName::ArrowUpDown,
                    SORT_ICON_SIZE,
                    self.theme.muted,
                ))
                .when(show_label, |button| button.child(label))
                .child(
                    canvas(
                        move |bounds, _, _| place.set(bounds),
                        |bounds, (), _, _| {
                            #[cfg(feature = "ui-harness")]
                            crate::harness::record_polish_target(
                                "mail-list-sort".to_owned(),
                                bounds,
                            );
                            #[cfg(not(feature = "ui-harness"))]
                            let _ = bounds;
                        },
                    )
                    .absolute()
                    .inset_0(),
                ),
            title,
        );
        (
            Self::on_control(
                control,
                move |this, window, cx| {
                    let menu = if outbox {
                        this.outbox_sort_menu()
                    } else {
                        this.list_sort_menu()
                    };
                    let anchor = bounds.get();
                    this.open_menu_at(menu, anchor.center(), Some(anchor), window, cx);
                },
                cx,
            ),
            reserved,
        )
    }

    pub(in crate::views) fn search_results_head(&self, sort: Stateful<Div>) -> Div {
        let count = self.search_total.map(|count| {
            self.i18n
                .text("native.search.matches")
                .replace("{count}", &count.to_string())
        });
        div()
            .flex()
            .flex_col()
            .w_full()
            .text_sm()
            .text_color(rgb(self.theme.muted))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(SPACING[2]))
                    .when_some(count, |row, count| {
                        let count = div().flex_1().min_w_0().truncate().child(count);
                        #[cfg(feature = "ui-harness")]
                        let count = count
                            .relative()
                            .child(crate::harness::measure_polish_target("search-result-count"));
                        row.child(count)
                    })
                    .child(sort),
            )
            .when(
                self.search_positions_incomplete && self.search_total.is_some(),
                |head| head.child(self.i18n.text("native.search.positions_incomplete")),
            )
    }

    pub(in crate::views) fn list_sort_menu(&self) -> ui::context_menu::Menu {
        use ui::context_menu::{Menu, MenuItem};
        let searching = self.query.search_text().is_some();
        let current = self.displayed_list_sort();
        Menu {
            title: self.i18n.text("native.search.sort").to_owned(),
            items: SORTS
                .into_iter()
                .filter(|sort| *sort != SearchSort::Relevance || self.can_rank_search())
                .map(|sort| {
                    let item =
                        MenuItem::new(self.i18n.text(sort_label(sort)), move |this, w, cx| {
                            if searching {
                                this.search_sort = sort;
                            } else {
                                this.folder_sort = sort;
                            }
                            this.persist_native(w, cx);
                            this.refresh_data(Refresh::Replace, w, cx);
                            cx.notify();
                        });
                    if sort == current {
                        item.icon(IconName::Check)
                    } else {
                        item
                    }
                })
                .collect(),
        }
    }
}
