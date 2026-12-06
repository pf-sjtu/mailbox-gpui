//! 将不可信邮件正文映射到封闭文档，再交给原生阅读器。

use std::sync::Arc;
use url::Url;

mod parser;
mod plain;
pub(crate) mod remote;
pub mod render;
pub mod safe_preview;
mod source;

pub use parser::parse_html;
pub use plain::parse_plain_text;

/// 经过净化和预算裁剪的正文。
#[derive(Clone, Debug, Default)]
pub struct SafeDocument {
    blocks: Vec<Block>,
    blocked_remote_images: usize,
    has_complex_layout: bool,
    truncated: bool,
}

impl SafeDocument {
    /// 正文的顶层内容块。
    #[must_use]
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }
    /// 默认拦截的远程图片数量。
    #[must_use]
    pub const fn blocked_remote_images(&self) -> usize {
        self.blocked_remote_images
    }
    /// 邮件包含原生规格不能完整保留的复杂布局。
    #[must_use]
    pub const fn has_complex_layout(&self) -> bool {
        self.has_complex_layout
    }
    /// 输入或结构超出预算。
    #[must_use]
    pub const fn truncated(&self) -> bool {
        self.truncated
    }

    /// 按正文顺序访问已校验链接。
    pub fn links(&self) -> impl Iterator<Item = &Link> + '_ {
        let mut links = Vec::new();
        collect_links(&self.blocks, &mut links);
        links.into_iter()
    }

    pub(crate) fn inline_image_keys(&self) -> std::collections::HashSet<u64> {
        let mut keys = std::collections::HashSet::new();
        collect_inline_image_keys(&self.blocks, &mut keys);
        keys
    }
}

fn collect_inline_image_keys(blocks: &[Block], keys: &mut std::collections::HashSet<u64>) {
    use mailbox_service::sync_commands::MailAttachmentDto;
    for block in blocks {
        match block {
            Block::Image {
                source: ImageSource::DataUri(image),
                ..
            } => {
                keys.insert(MailAttachmentDto::image_key(&image.bytes));
            }
            Block::Quote { blocks, .. } => collect_inline_image_keys(blocks, keys),
            Block::List { items, .. } => {
                for item in items {
                    collect_inline_image_keys(item, keys);
                }
            }
            _ => {}
        }
    }
}

fn collect_links<'a>(blocks: &'a [Block], links: &mut Vec<&'a Link>) {
    fn spans<'a>(runs: &'a [InlineSpan], links: &mut Vec<&'a Link>) {
        links.extend(runs.iter().filter_map(|run| run.link.as_ref()));
    }
    for block in blocks {
        match block {
            Block::Paragraph(text) | Block::Heading { text, .. } => spans(text, links),
            Block::Quote { blocks, .. } => collect_links(blocks, links),
            Block::List { items, .. } => {
                for item in items {
                    collect_links(item, links);
                }
            }
            Block::Table { rows, .. } => {
                for cell in rows.iter().flatten() {
                    spans(cell, links);
                }
            }
            _ => {}
        }
    }
}

/// 在原生阅读器中允许的内容块。
#[derive(Clone, Debug)]
pub enum Block {
    /// 一级到六级标题。
    Heading {
        /// 标题级别。
        level: u8,
        /// 排版片段。
        text: Vec<InlineSpan>,
    },
    /// 普通段落，可以包含强弱样式和链接。
    Paragraph(Vec<InlineSpan>),
    /// 有序或无序列表。
    List {
        /// 开始编号，为 None 时显示项目符号。
        start: Option<i64>,
        /// 可含嵌套列表的条目。
        items: Vec<Vec<Self>>,
    },
    /// 引用与历史回复。
    Quote {
        /// 默认收起。
        folded: bool,
        /// 引用层次。
        depth: usize,
        /// 内容块。
        blocks: Vec<Self>,
    },
    /// 保留换行和空格的代码。
    CodeBlock(String),
    /// 水平分隔线。
    HorizontalRule,
    /// 宽度和行列数受限的表格。
    Table {
        /// 行、单元格及行内片段。
        rows: Vec<Vec<Vec<InlineSpan>>>,
        /// 有行或列被裁剪。
        truncated: bool,
    },
    /// 图片资源描述，只有宿主可以授权远程加载。
    Image {
        /// 安全分类后的来源。
        source: ImageSource,
        /// 替代文字。
        alt: String,
    },
    /// 文档内跳转目标。
    Anchor(String),
}

/// 一段有统一样式和目的地的文字。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct InlineSpan {
    /// 片段文字。
    pub text: String,
    /// 可以叠加的文字样式。
    pub style: InlineStyle,
    /// 校验后的可选链接。
    pub link: Option<Link>,
}

/// 可叠加的行内样式。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "独立的 HTML 行内样式可以任意组合"
)]
pub struct InlineStyle {
    /// 加粗。
    pub bold: bool,
    /// 斜体。
    pub italic: bool,
    /// 下划线。
    pub underline: bool,
    /// 删除线。
    pub strike: bool,
    /// 行内代码。
    pub code: bool,
}

/// 链接目标类型。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Link {
    /// 绝对 HTTP(S) 地址，显示域名可通过 `host_str` 读取。
    External(Url),
    /// 交应用处理的邮件撰写参数。
    Mailto(Mailto),
    /// 文档内锚点。
    Anchor(String),
}

/// 解析出的 mailto 字段。调用方须继续校验收件地址以及任何实际发送意图。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Mailto {
    /// 收件人。
    pub to: Vec<String>,
    /// 抄送。
    pub cc: Vec<String>,
    /// 密送。
    pub bcc: Vec<String>,
    /// 主题。
    pub subject: String,
    /// 正文。
    pub body: String,
}

/// 原生图片来源。
#[derive(Clone, Debug)]
pub enum ImageSource {
    /// 当前邮件的 Content-ID。
    Cid(String),
    /// 有界的内联光栅位图。
    DataUri(DataImage),
    /// 默认拦截的 HTTP(S) 图片。
    Remote(Url),
    /// 空、未识别或不允许的来源。
    Unavailable,
}

/// 内联静态位图，解析器校验类型、编码和尺寸上限。
#[derive(Clone, Debug)]
pub struct DataImage {
    format: gpui_kit::ImageFormat,
    bytes: Arc<[u8]>,
    width: u16,
    height: u16,
}
