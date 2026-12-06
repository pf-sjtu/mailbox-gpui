//! 原生文字行、链接点击区域及正文搜索。

use super::{Block, InlineSpan, Link, Reader, selectable::SelectableRun};
use crate::theme::MailboxTheme;
use gpui_kit::{
    AnyElement, ClickEvent, Element as _, FontStyle, FontWeight, InteractiveElement as _,
    InteractiveText, IntoElement, MouseButton, ParentElement as _, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, StrikethroughStyle, StyledText, TextLayout, TextRun,
    UnderlineStyle, div, font, px, rgb,
};
use std::{
    cell::{Cell, RefCell},
    ops::Range,
};

impl Reader<'_, '_> {
    #[allow(
        clippy::too_many_lines,
        reason = "同一原生文字布局按构造、链接命中和选择的顺序声明"
    )]
    pub(super) fn spans(&self, spans: &[InlineSpan], heading: bool) -> AnyElement {
        let text: String = spans.iter().map(|span| span.text.as_str()).collect();
        let matches = search_ranges(&text, self.options.search_term);
        let active = self.state.search.active_in(matches.len());
        let mut ranges = Vec::new();
        let mut links = Vec::new();
        let mut runs = Vec::new();
        let mut start = 0;
        let mut highlight = 0;
        for span in spans {
            let end = start + span.text.len();
            if let Some(link) = &span.link {
                links.push((
                    link.clone(),
                    if let Link::Anchor(target) = link {
                        self.blocks
                            .iter()
                            .position(|block| contains_anchor(block, target))
                            .map(|index| index + 1)
                    } else {
                        None
                    },
                ));
                ranges.push(start..end);
            }
            let run = text_run(span, heading, self.theme);
            while start < end {
                while matches
                    .get(highlight)
                    .is_some_and(|found| found.end <= start)
                {
                    highlight += 1;
                }
                let (limit, marked) = matches.get(highlight).map_or((end, false), |found| {
                    if start >= found.start {
                        (end.min(found.end), true)
                    } else {
                        (end.min(found.start), false)
                    }
                });
                let mut part = run.clone();
                part.len = limit - start;
                if marked {
                    if active == Some(highlight) {
                        part.background_color = Some(rgb(self.theme.unread).into());
                        part.color = rgb(self.theme.surface).into();
                    } else {
                        part.background_color = Some(self.theme.selection_bg.hsla());
                    }
                }
                runs.push(part);
                start = limit;
            }
        }
        let text = SharedString::from(text);
        let styled = StyledText::new(text.clone()).with_runs(runs);
        let layout = styled.layout().clone();
        self.state
            .search
            .register(self.top_level_index.get(), styled.layout(), &matches);
        let order = {
            let mut paragraphs = self.state.rendered_text.borrow_mut();
            paragraphs.push(text.clone());
            paragraphs.len() as u64
        };
        let id = spans.as_ptr().addr();
        let child = if ranges.is_empty() {
            styled.into_any_element()
        } else {
            let callback = self.options.on_link.clone();
            let scroll = self.state.scroll.clone();
            let clickable = links.clone();
            let activation_layout = layout.clone();
            let activation_ranges = ranges.clone();
            // InteractiveText 只画精确的链接指针，实际激活使用带鼠标键和位移的点击事件。
            let interactive = InteractiveText::new(("mail-link", id), styled)
                .on_click(ranges.clone(), |_, _, _| {});
            let link = div()
                .id(("mail-link-target", id))
                .child(interactive)
                .on_click(move |event, window, cx| {
                    let ClickEvent::Mouse(mouse) = event else {
                        return;
                    };
                    let delta = mouse.up.position - mouse.down.position;
                    if delta.x.abs() > px(4.) || delta.y.abs() > px(4.) {
                        return;
                    }
                    if let (Ok(start), Ok(end)) = (
                        activation_layout.index_for_position(mouse.down.position),
                        activation_layout.index_for_position(mouse.up.position),
                    ) && let Some(index) = activation_ranges
                        .iter()
                        .position(|range| range.contains(&start) && range.contains(&end))
                        && let Some((link, target)) = clickable.get(index)
                    {
                        if let Some(target) = target {
                            scroll.scroll_to_item(*target);
                            window.refresh();
                        }
                        if let Some(callback) = &callback {
                            callback(link, window, cx);
                        }
                    }
                });
            if let Some(callback) = self.options.on_link_context.clone() {
                let layout = layout.clone();
                #[cfg(feature = "ui-harness")]
                let marker = {
                    use gpui_kit::{Styled as _, canvas};
                    let layout = layout.clone();
                    let range = ranges.first().cloned();
                    canvas(
                        |_, _, _| (),
                        move |_, (), _, _| {
                            if let Some(start) = range
                                .as_ref()
                                .and_then(|range| layout.position_for_index(range.start + 2))
                            {
                                crate::harness::record_polish_target(
                                    "reader-link".to_owned(),
                                    gpui_kit::Bounds::new(start, gpui_kit::size(px(2.), px(18.))),
                                );
                            }
                        },
                    )
                    .absolute()
                    .inset_0()
                };
                #[cfg(feature = "ui-harness")]
                let link = {
                    use gpui_kit::Styled as _;
                    link.relative().child(marker)
                };
                link.on_mouse_down(MouseButton::Right, move |event, window, cx| {
                    if let Ok(index) = layout.index_for_position(event.position)
                        && let Some(hit) = ranges.iter().position(|range| range.contains(&index))
                        && let Some((link, _)) = links.get(hit)
                    {
                        cx.stop_propagation();
                        callback(link, event.position, window, cx);
                    }
                })
                .into_any_element()
            } else {
                link.into_any_element()
            }
        };
        SelectableRun {
            child,
            text,
            layout,
            order,
            all: self.state.selection_all.get(),
            selection_color: self.theme.selection_bg.hsla(),
            selection_focus: self.options.selection_focus.clone(),
        }
        .into_any()
    }
}

/// 记录当前渲染中匹配的顺序及它们对应的正文滚动子项。
#[derive(Default)]
pub(super) struct FindState {
    term: RefCell<String>,
    targets: RefCell<Vec<MatchTarget>>,
    active: Cell<usize>,
}

struct MatchTarget {
    block: usize,
    layout: TextLayout,
    start: usize,
}

impl FindState {
    pub(super) fn prepare(&self, term: &str) {
        let mut current = self.term.borrow_mut();
        if current.as_str() != term {
            current.clear();
            current.push_str(term);
            self.active.set(0);
        }
        self.targets.borrow_mut().clear();
    }

    fn active_in(&self, count: usize) -> Option<usize> {
        self.active
            .get()
            .checked_sub(self.targets.borrow().len())
            .filter(|index| *index < count)
    }

    fn register(&self, block: usize, layout: &TextLayout, matches: &[Range<usize>]) {
        self.targets
            .borrow_mut()
            .extend(matches.iter().map(|found| MatchTarget {
                block,
                layout: layout.clone(),
                start: found.start,
            }));
    }

    pub(super) fn status(&self) -> (usize, usize) {
        let count = self.targets.borrow().len();
        (
            if count == 0 {
                0
            } else {
                self.active.get().min(count - 1) + 1
            },
            count,
        )
    }

    pub(super) fn step(&self, previous: bool, scroll: &ScrollHandle) {
        let targets = self.targets.borrow();
        let count = targets.len();
        if count == 0 {
            return;
        }
        let index = self.active.get().min(count - 1);
        let next = if previous {
            (index + count - 1) % count
        } else {
            (index + 1) % count
        };
        self.active.set(next);
        let target = &targets[next];
        let Some(point) = target.layout.position_for_index(target.start) else {
            scroll.scroll_to_item(target.block);
            return;
        };
        let bounds = scroll.bounds();
        let mut offset = scroll.offset();
        if point.y < bounds.top() || point.y + px(22.) > bounds.bottom() {
            offset.y = (offset.y + bounds.top() + bounds.size.height / 3. - point.y)
                .clamp(-scroll.max_offset().y, px(0.));
            scroll.set_offset(offset);
        }
    }
}

pub(super) fn quote_match_count(blocks: &[Block], term: &str) -> usize {
    if term.trim().is_empty() {
        return 0;
    }
    let in_spans = |spans: &[InlineSpan]| {
        let text: String = spans.iter().map(|span| span.text.as_str()).collect();
        search_ranges(&text, term).len()
    };
    blocks
        .iter()
        .map(|block| match block {
            Block::Heading { text, .. } | Block::Paragraph(text) => in_spans(text),
            Block::Quote { blocks, .. } => quote_match_count(blocks, term),
            Block::List { items, .. } => {
                items.iter().map(|item| quote_match_count(item, term)).sum()
            }
            Block::CodeBlock(code) => search_ranges(code, term).len(),
            Block::Table { rows, .. } => rows.iter().flatten().map(|cell| in_spans(cell)).sum(),
            _ => 0,
        })
        .sum()
}

pub(super) fn expand_matching_quotes(
    blocks: &[Block],
    term: &str,
    collapsed: &mut std::collections::HashMap<usize, bool>,
) {
    for block in blocks {
        match block {
            Block::Quote { blocks, .. } if quote_match_count(blocks, term) > 0 => {
                collapsed.insert(std::ptr::from_ref(block).addr(), false);
                expand_matching_quotes(blocks, term, collapsed);
            }
            Block::List { items, .. } => {
                for item in items {
                    expand_matching_quotes(item, term, collapsed);
                }
            }
            _ => {}
        }
    }
}

impl Reader<'_, '_> {
    pub(super) fn code_text(&self, code: &str) -> AnyElement {
        self.spans(
            &[InlineSpan {
                text: code.to_owned(),
                style: super::super::InlineStyle {
                    code: true,
                    ..Default::default()
                },
                ..Default::default()
            }],
            false,
        )
    }
}

fn contains_anchor(block: &Block, target: &str) -> bool {
    match block {
        Block::Anchor(name) => name == target,
        Block::Quote { blocks, .. } => blocks.iter().any(|block| contains_anchor(block, target)),
        Block::List { items, .. } => items
            .iter()
            .flatten()
            .any(|block| contains_anchor(block, target)),
        _ => false,
    }
}

fn text_run(span: &InlineSpan, heading: bool, theme: MailboxTheme) -> TextRun {
    let style = span.style;
    let mut face = font(if style.code {
        "Cascadia Mono"
    } else {
        "Segoe UI"
    });
    if heading || style.bold {
        face.weight = FontWeight::SEMIBOLD;
    }
    if style.italic {
        face.style = FontStyle::Italic;
    }
    TextRun {
        font: face,
        color: rgb(if span.link.is_some() {
            theme.unread
        } else if heading {
            theme.text_strong
        } else {
            theme.foreground
        })
        .into(),
        background_color: style.code.then(|| rgb(theme.secondary).into()),
        underline: (style.underline || span.link.is_some()).then_some(UnderlineStyle {
            thickness: px(1.),
            ..UnderlineStyle::default()
        }),
        strikethrough: style.strike.then_some(StrikethroughStyle {
            thickness: px(1.),
            ..StrikethroughStyle::default()
        }),
        ..TextRun::default()
    }
}

fn search_ranges(text: &str, term: &str) -> Vec<Range<usize>> {
    let term = term.trim();
    if term.is_empty() {
        return Vec::new();
    }
    // ASCII 大小写折叠保留 UTF-8 偏移，同时直接匹配中文。
    text.to_ascii_lowercase()
        .match_indices(&term.to_ascii_lowercase())
        .map(|(start, found)| start..start + found.len())
        .collect()
}
