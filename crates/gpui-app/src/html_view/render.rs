//! 纯原生正文元素。所有资源授权和打开行为由宿主显式处理。

mod selectable;
mod text;

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::Arc,
};

use gpui_kit::{
    AnyElement, App, FocusHandle, Image, InteractiveElement, IntoElement, ParentElement,
    RenderImage, ScrollHandle, StatefulInteractiveElement, Styled, StyledImage, Window, div, img,
    px, rgb,
};
use gpui_kit::{
    component::button::{Button, ButtonVariants},
    prelude::FluentBuilder,
};

use super::{Block, ImageSource, InlineSpan, Link, SafeDocument};
use crate::{
    i18n::I18n,
    theme::{FONT_SIZES, ListDensity, MailboxTheme, RADII, SPACING, ThemeMode, ThemePalette},
    views::{
        icons::{IconName, icon},
        ui,
    },
};

/// 点击的已校验链接，经业务确认后再决定打开方式。
pub type LinkHandler = Rc<dyn Fn(&Link, &mut Window, &mut App)>;
/// 已校验链接的右键回调。
pub type LinkContextHandler =
    Rc<dyn Fn(&Link, gpui_kit::Point<gpui_kit::Pixels>, &mut Window, &mut App)>;
/// 由宿主提供已解码、已授权的 CID 或远程位图。
pub type BitmapProvider = Rc<dyn Fn(&ImageSource) -> Option<Arc<RenderImage>>>;

/// 当前阅读器显示选项。
#[derive(Default)]
pub struct ReaderOptions<'a> {
    /// 界面语言。
    pub i18n: I18n,
    /// 暗色主题下使用原始浅色阅读底。
    pub original_light_bg: bool,
    /// 正文查找词。
    pub search_term: &'a str,
    /// 邮件链接处理回调。
    pub on_link: Option<LinkHandler>,
    /// 链接指针命中后提供复制入口。
    pub on_link_context: Option<LinkContextHandler>,
    /// 由宿主管理的已授权图像缓存。
    pub bitmaps: Option<BitmapProvider>,
    /// 已授权且校验通过的原生远图。
    pub remote_images: Option<&'a HashMap<url::Url, Arc<Image>>>,
    /// 主阅读器在正文外统一显示远图提示。
    pub remote_notice_in_header: bool,
    /// 焦点移出阅读区时降低选区的视觉强度。
    pub(crate) selection_focus: Option<FocusHandle>,
}

/// 单封邮件的展开状态和滚动位置。切换邮件时创建新状态。
#[derive(Default)]
pub struct ReaderState {
    quotes: Rc<RefCell<HashMap<usize, bool>>>,
    scroll: ScrollHandle,
    quote_focus: RefCell<HashMap<usize, FocusHandle>>,
    hidden_matches: Cell<usize>,
    local_images: RefCell<HashMap<usize, Arc<Image>>>,
    search: text::FindState,
    selection_all: Cell<bool>,
    rendered_text: RefCell<Vec<gpui_kit::SharedString>>,
}

impl ReaderState {
    pub(crate) fn select_all(&self, all: bool) {
        self.selection_all.set(all);
    }

    pub(crate) fn all_selected_text(&self) -> Option<String> {
        self.selection_all.get().then(|| {
            self.rendered_text
                .borrow()
                .iter()
                .map(AsRef::as_ref)
                .collect::<Vec<&str>>()
                .join("\n")
        })
    }
    /// 释放当前阅读器使用的 GPUI 缓存资源。
    pub fn release_images(&self, cx: &mut App) {
        for (_, image) in self.local_images.borrow_mut().drain() {
            image.remove_asset(cx);
        }
    }

    pub(crate) fn match_status(&self) -> (usize, usize) {
        self.search.status()
    }

    pub(crate) fn step_match(&self, previous: bool) {
        self.search.step(previous, &self.scroll);
    }

    pub(crate) fn scroll_to_tail(&self) {
        self.scroll
            .set_offset(gpui_kit::point(px(0.), -self.scroll.max_offset().y));
    }

    #[cfg(feature = "ui-harness")]
    pub(crate) fn harness_at_tail(&self) -> bool {
        let limit = self.scroll.max_offset().y;
        limit > px(0.) && (self.scroll.offset().y + limit).abs() < px(1.)
    }

    pub(crate) fn hidden_match_count(&self) -> usize {
        self.hidden_matches.get()
    }

    pub(crate) fn expand_matching_quotes(&self, doc: &SafeDocument, term: &str) {
        if !term.trim().is_empty() {
            text::expand_matching_quotes(doc.blocks(), term, &mut self.quotes.borrow_mut());
        }
    }

    /// 构造可滚动的 GPUI 元素树。
    #[must_use]
    pub fn render(
        &self,
        doc: &SafeDocument,
        theme: MailboxTheme,
        options: &ReaderOptions<'_>,
    ) -> AnyElement {
        self.render_with_tail(doc, theme, options, None, None)
    }

    pub(crate) fn render_with_tail(
        &self,
        doc: &SafeDocument,
        theme: MailboxTheme,
        options: &ReaderOptions<'_>,
        tail: Option<AnyElement>,
        cx: Option<&App>,
    ) -> AnyElement {
        let ink = if options.original_light_bg && theme.dark {
            MailboxTheme::resolve(
                ThemePalette::SandGraphite,
                ThemeMode::Light,
                ListDensity::Standard,
                false,
            )
        } else {
            theme
        };
        self.search.prepare(options.search_term);
        self.hidden_matches.set(0);
        self.rendered_text.borrow_mut().clear();
        let view = Reader {
            state: self,
            options,
            theme: ink,
            blocks: doc.blocks(),
            top_level_index: Cell::new(0),
            app: cx,
        };
        let mut column = div()
            .id("message-body")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .px(px(ui::READER_INSET))
            .py(px(if tail.is_some() {
                SPACING[1]
            } else {
                SPACING[4]
            }))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .bg(rgb(ink.surface))
            .text_color(rgb(ink.foreground))
            .text_size(px(FONT_SIZES[3]))
            .whitespace_normal()
            .line_height(px(22.));
        let mut content = div()
            .flex_none()
            .w_full()
            .max_w(px(ui::READER_TEXT_WIDTH))
            .flex()
            .flex_col()
            .gap(px(SPACING[4]));
        // 每个正文块是滚动容器的直接子元素，供锚点定位。
        let blocked = doc
            .blocked_remote_images()
            .saturating_sub(options.remote_images.map_or(0, HashMap::len));
        let blocked = if options.remote_notice_in_header {
            0
        } else {
            blocked
        };
        let banner = if blocked == 0 {
            String::new()
        } else {
            options
                .i18n
                .text("native.reader.remoteBlockedCount")
                .replace("{count}", &blocked.to_string())
        };
        content = content.when(blocked > 0, |content| content.child(view.notice(banner)));
        if doc.truncated() {
            content =
                content.child(view.notice(options.i18n.text("native.reader.documentTruncated")));
        }
        column = column.child(content.when(blocked > 0 || doc.truncated(), |content| {
            content.mb(px(SPACING[4]))
        }));
        for (index, block) in doc.blocks().iter().enumerate() {
            view.top_level_index.set(index + 1);
            column = column.child(
                div()
                    .flex_none()
                    .min_w_0()
                    .w_full()
                    .max_w(px(ui::READER_TEXT_WIDTH))
                    .when(!matches!(block, Block::Anchor(_)), |el| {
                        el.mb(px(SPACING[4]))
                    })
                    .child(view.block(block)),
            );
        }
        column.children(tail).into_any_element()
    }
}

struct Reader<'a, 'b> {
    state: &'a ReaderState,
    options: &'a ReaderOptions<'b>,
    theme: MailboxTheme,
    blocks: &'a [Block],
    top_level_index: Cell<usize>,
    app: Option<&'a App>,
}

fn image_layout(width: u16, height: u16) -> (f32, f32) {
    let width = f32::from(width);
    let height = f32::from(height);
    let aspect = width / height;
    (width.min(460. * aspect), aspect)
}

impl Reader<'_, '_> {
    fn block(&self, block: &Block) -> AnyElement {
        let id = std::ptr::from_ref(block).addr();
        match block {
            Block::Heading { level, text } => {
                let size = FONT_SIZES[match level {
                    1 => 6,
                    2 => 5,
                    3 => 4,
                    _ => 3,
                }];
                div()
                    .text_size(px(size))
                    .line_height(px((size * 1.3).max(22.)))
                    .child(self.spans(text, true))
                    .into_any_element()
            }
            Block::Paragraph(text) => self.spans(text, false),
            Block::Quote {
                folded,
                depth: _,
                blocks,
            } => self.quote(id, *folded, blocks),
            Block::List { start, items } => div()
                .flex()
                .flex_col()
                .gap(px(SPACING[2]))
                .children(items.iter().enumerate().map(|(index, item)| {
                    let bullet = start.map_or_else(
                        || "•".into(),
                        |n| {
                            format!(
                                "{}.",
                                n.saturating_add(i64::try_from(index).unwrap_or(i64::MAX))
                            )
                        },
                    );
                    div()
                        .flex()
                        .gap(px(SPACING[2]))
                        .child(
                            div()
                                .flex_none()
                                .text_color(rgb(self.theme.muted))
                                .child(bullet),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(SPACING[1]))
                                .children(item.iter().map(|block| self.block(block))),
                        )
                }))
                .into_any_element(),
            Block::CodeBlock(code) => div()
                .id(("code", id))
                .min_w_0()
                .overflow_x_scroll()
                .bg(rgb(self.theme.secondary))
                .rounded(px(RADII[0]))
                .p(px(SPACING[4]))
                .font_family("Cascadia Mono")
                .whitespace_nowrap()
                .child(self.code_text(code))
                .into_any_element(),
            Block::HorizontalRule => div()
                .border_t_1()
                .border_color(rgb(self.theme.border))
                .into_any_element(),
            Block::Table { rows, truncated } => self.table(id, rows, *truncated),
            Block::Image { source, alt } => self.image(id, source, alt),
            Block::Anchor(_) => div().h(px(0.)).into_any_element(),
        }
    }

    fn quote(&self, id: usize, folded: bool, blocks: &[Block]) -> AnyElement {
        let collapsed = self
            .state
            .quotes
            .borrow()
            .get(&id)
            .copied()
            .unwrap_or(folded);
        let key = if collapsed {
            "native.reader.quoteExpand"
        } else {
            "native.reader.quoteCollapse"
        };
        let label = self.options.i18n.text(key);
        let hidden = if collapsed {
            text::quote_match_count(blocks, self.options.search_term)
        } else {
            0
        };
        self.state
            .hidden_matches
            .set(self.state.hidden_matches.get() + hidden);
        let label = if hidden == 0 {
            label.to_owned()
        } else {
            let count = self
                .options
                .i18n
                .text("native.reader.quoteMatches")
                .replace("{count}", &hidden.to_string());
            format!("{label} · {count}")
        };
        let quotes = Rc::clone(&self.state.quotes);
        let focus = self.app.map(|cx| {
            self.state
                .quote_focus
                .borrow_mut()
                .entry(id)
                .or_insert_with(|| cx.focus_handle())
                .clone()
        });
        #[cfg(feature = "ui-harness")]
        if let Some(focus) = focus.as_ref() {
            crate::harness::record_quote_focus(focus);
        }
        let toggle = Button::new(("quote-toggle", id))
            .secondary()
            .outline()
            .tab_stop(true)
            .label(label)
            .icon(if collapsed {
                IconName::ChevronRight
            } else {
                IconName::ChevronDown
            })
            .h(px(30.))
            .self_start()
            .aria_expanded(!collapsed)
            .when_some(focus, |button, focus| button.track_focus(&focus))
            .on_click(move |_, window, _| {
                quotes.borrow_mut().insert(id, !collapsed);
                window.refresh();
            });
        #[cfg(feature = "ui-harness")]
        let toggle = crate::harness::control_target(
            if collapsed {
                "quote-collapsed"
            } else {
                "quote-expanded"
            },
            toggle,
        )
        .self_start();
        div()
            .border_l_2()
            .border_color(rgb(self.theme.border_soft))
            .pl(px(SPACING[4]))
            .flex()
            .flex_col()
            .gap(px(SPACING[2]))
            .child(toggle)
            .when(!collapsed, |el| {
                el.children(blocks.iter().map(|block| self.block(block)))
            })
            .into_any_element()
    }

    fn table(&self, id: usize, rows: &[Vec<Vec<InlineSpan>>], truncated: bool) -> AnyElement {
        let columns = rows.iter().map(Vec::len).max().unwrap_or_default();
        let wide = columns > 4;
        let table_width = 96. * f32::from(u16::try_from(columns).unwrap_or(u16::MAX));
        let grid = div()
            .w_full()
            .when(wide, |el| el.min_w(px(table_width)))
            .border_1()
            .border_color(rgb(self.theme.border_soft))
            .rounded(px(RADII[1]))
            .children(rows.iter().enumerate().map(|(index, row)| {
                div()
                    .flex()
                    .w_full()
                    .when(index % 2 == 0, |row| row.bg(rgb(self.theme.surface_raised)))
                    .children((0..columns).map(|column| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .px(px(SPACING[3]))
                            .py(px(SPACING[2]))
                            .when(index + 1 < rows.len(), Styled::border_b_1)
                            .when(column + 1 < columns, Styled::border_r_1)
                            .border_color(rgb(self.theme.border_soft))
                            .children(row.get(column).map(|cell| self.spans(cell, false)))
                    }))
            }));
        div()
            .min_w_0()
            .w_full()
            .child(
                div()
                    .id(("table", id))
                    .w_full()
                    .when(wide, StatefulInteractiveElement::overflow_x_scroll)
                    .child(grid),
            )
            .when(truncated, |el| {
                el.child(self.notice(self.options.i18n.text("native.reader.tableTruncated")))
            })
            .into_any_element()
    }

    fn image(&self, id: usize, source: &ImageSource, alt: &str) -> AnyElement {
        if let ImageSource::DataUri(image) = source {
            let bitmap = self
                .state
                .local_images
                .borrow_mut()
                .entry(id)
                .or_insert_with(|| Arc::new(Image::from_bytes(image.format, image.bytes.to_vec())))
                .clone();
            let (width, aspect) = image_layout(image.width, image.height);
            return div()
                .flex_none()
                .w_full()
                .max_w(px(width))
                .aspect_ratio(aspect)
                .overflow_hidden()
                .child(
                    img(bitmap)
                        .w_full()
                        .h_full()
                        .object_fit(gpui_kit::ObjectFit::Contain),
                )
                .into_any_element();
        }
        if let ImageSource::Remote(url) = source
            && let Some(image) = self
                .options
                .remote_images
                .and_then(|images| images.get(url))
        {
            return img(image.clone())
                .max_w_full()
                .max_h(px(460.))
                .object_fit(gpui_kit::ObjectFit::Contain)
                .into_any_element();
        }
        if matches!(source, ImageSource::Cid(_) | ImageSource::Remote(_))
            && let Some(bitmap) = self
                .options
                .bitmaps
                .as_ref()
                .and_then(|provide| provide(source))
        {
            return img(bitmap)
                .max_w_full()
                .max_h(px(460.))
                .object_fit(gpui_kit::ObjectFit::Contain)
                .into_any_element();
        }
        let label = match source {
            ImageSource::Remote(url) => format!(
                "{} · {}",
                self.options.i18n.text("native.reader.remoteBlocked"),
                url.host_str().unwrap_or_default()
            ),
            _ => self
                .options
                .i18n
                .text("native.reader.imageUnavailable")
                .to_owned(),
        };
        if matches!(source, ImageSource::Remote(_)) {
            return ui::tooltip(
                div()
                    .id(("remote-image", id))
                    .flex()
                    .self_start()
                    .when(alt.is_empty(), |el| el.w(px(28.)))
                    .max_w_full()
                    .items_center()
                    .gap(px(SPACING[1]))
                    .px(px(SPACING[1]))
                    .py(px(SPACING[0]))
                    .rounded(px(RADII[0]))
                    .border_1()
                    .border_color(rgb(self.theme.border_soft))
                    .text_color(rgb(self.theme.muted))
                    .text_size(px(FONT_SIZES[1]))
                    .child(icon(IconName::ImageOff, 14., self.theme.muted))
                    .children((!alt.is_empty()).then(|| div().min_w_0().child(alt.to_owned()))),
                label,
            )
            .into_any_element();
        }
        let message = if alt.is_empty() {
            label
        } else {
            format!("{label}\n{alt}")
        };
        self.notice(message).into_any_element()
    }

    fn notice(&self, text: impl Into<gpui_kit::SharedString>) -> gpui_kit::Div {
        div()
            .rounded(px(RADII[0]))
            .bg(rgb(self.theme.secondary))
            .px(px(SPACING[4]))
            .py(px(SPACING[2]))
            .text_color(rgb(self.theme.muted))
            .text_size(px(FONT_SIZES[1]))
            .child(text.into())
    }
}

#[cfg(test)]
mod tests {
    use super::{ListDensity, MailboxTheme, ReaderOptions, ReaderState, ThemeMode, ThemePalette};
    use crate::html_view::parse_html;

    #[test]
    fn reader_search_distinguishes_folded_history_and_visible_matches() {
        let document = parse_html(concat!(
            "<p>Proof and <b>pr</b>oof in the current reply.</p>",
            "<div class=\"gmail_quote\"><p>Proof in history.</p>",
            "<p>Another proof in history.</p></div>",
            "<div class=\"gmail_quote\"><p>Unrelated history.</p></div>"
        ));
        let theme = MailboxTheme::resolve(
            ThemePalette::SandGraphite,
            ThemeMode::Dark,
            ListDensity::Standard,
            true,
        );
        let reader = ReaderState::default();
        let mut options = ReaderOptions {
            search_term: " PROOF ",
            original_light_bg: true,
            ..ReaderOptions::default()
        };
        let _ = reader.render(&document, theme, &options);
        assert_eq!(reader.match_status(), (1, 2));
        assert_eq!(reader.hidden_match_count(), 2);
        reader.expand_matching_quotes(&document, options.search_term);
        let _ = reader.render(&document, theme, &options);
        assert_eq!(reader.match_status(), (1, 4));
        assert_eq!(reader.hidden_match_count(), 0);
        assert_eq!(reader.quotes.borrow().len(), 1);

        options.search_term = "absent";
        let _ = reader.render(&document, theme, &options);
        reader.step_match(false);
        assert_eq!(reader.match_status(), (0, 0));
    }
}

#[cfg(test)]
mod image_layout_tests {
    use super::image_layout;

    #[test]
    fn tall_image_reserves_its_scaled_aspect_ratio() {
        let (max_width, aspect) = image_layout(1200, 1600);
        assert!((max_width - 345.).abs() < f32::EPSILON);
        assert!((max_width / aspect - 460.).abs() < f32::EPSILON);
        assert!((240. / aspect - 320.).abs() < f32::EPSILON);
    }
}
