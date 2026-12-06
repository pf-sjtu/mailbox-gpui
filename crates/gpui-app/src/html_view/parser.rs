//! HTML5 树修复由 Ammonia 完成。此处仅把已序列化的白名单文档转成封闭结构。

use html5ever::{
    tendril::StrTendril,
    tokenizer::{
        BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts,
    },
};
use std::cell::RefCell;

use super::{Block, InlineSpan, InlineStyle, Link, SafeDocument, source};

mod inline;
mod table;
#[cfg(test)]
mod tests;
mod visibility;

use inline::{inline_children, trim_inline_end};

pub(super) const MAX_NODES: usize = 12_000;
pub(super) const MAX_DEPTH: usize = 32;

#[derive(Default)]
struct Node {
    tag: String,
    attrs: Vec<(String, String)>,
    text: String,
    children: Vec<Self>,
}

impl Node {
    fn attr(&self, name: &str) -> &str {
        self.attrs
            .iter()
            .find(|(key, _)| key == name)
            .map_or("", |(_, value)| value)
    }
}

struct Tree {
    stack: Vec<Node>,
    nodes: usize,
    skipped: usize,
    truncated: bool,
    remote_images: usize,
}

impl Tree {
    fn start(&mut self, tag: Tag) {
        let void = matches!(tag.name.as_ref(), "img" | "br" | "hr");
        if self.skipped > 0 {
            self.skipped += usize::from(!void);
            return;
        }
        self.nodes += 1;
        if self.stack.len() >= MAX_DEPTH || self.nodes > MAX_NODES {
            self.truncated = true;
            self.skipped += usize::from(!void);
            return;
        }
        let node = Node {
            tag: tag.name.to_string(),
            attrs: tag
                .attrs
                .into_iter()
                .map(|a| (a.name.local.to_string(), a.value.to_string()))
                .collect(),
            ..Node::default()
        };
        if visibility::hidden(&node) {
            self.skipped += usize::from(!void);
            return;
        }
        if node.tag == "img" && source::remote_url(node.attr("src")).is_some() {
            self.remote_images += 1;
        }
        if void {
            self.add(node);
        } else {
            self.stack.push(node);
        }
    }

    fn close(&mut self) {
        if self.skipped > 0 {
            self.skipped -= 1;
        } else if self.stack.len() > 1 {
            let node = self.stack.pop().expect("根节点永不弹出");
            self.add(node);
        }
    }

    fn add(&mut self, node: Node) {
        self.stack
            .last_mut()
            .expect("解析根节点存在")
            .children
            .push(node);
    }

    fn text(&mut self, text: &str) {
        if self.skipped > 0 || self.nodes >= MAX_NODES {
            return;
        }
        let children = &mut self.stack.last_mut().expect("解析根节点存在").children;
        if let Some(previous) = children.last_mut().filter(|node| node.tag.is_empty()) {
            previous.text.push_str(text);
        } else {
            self.nodes += 1;
            children.push(Node {
                text: text.to_owned(),
                ..Node::default()
            });
        }
    }
}

struct Tokens(RefCell<Tree>);

impl TokenSink for Tokens {
    type Handle = ();

    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        let mut tree = self.0.borrow_mut();
        match token {
            Token::TagToken(tag) if tag.kind == TagKind::StartTag => tree.start(tag),
            Token::TagToken(_) => tree.close(),
            Token::CharacterTokens(text) => tree.text(&text),
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

/// 解析有界 HTML5 正文。处理期间不访问文件、网络或执行脚本。
#[must_use]
pub fn parse_html(raw: &str) -> SafeDocument {
    let clean = source::sanitize(raw, false);
    let tokenizer = Tokenizer::new(
        Tokens(RefCell::new(Tree {
            stack: vec![Node::default()],
            nodes: 0,
            skipped: 0,
            remote_images: 0,
            truncated: source::bounded(raw).len() != raw.len(),
        })),
        TokenizerOpts::default(),
    );
    let queue = BufferQueue::default();
    queue.push_back(StrTendril::from(clean));
    let _ = tokenizer.feed(&queue);
    tokenizer.end();
    let mut tree = tokenizer.sink.0.into_inner();
    tree.skipped = 0;
    while tree.stack.len() > 1 {
        tree.close();
    }

    let mut doc = SafeDocument {
        truncated: tree.truncated,
        blocked_remote_images: tree.remote_images,
        ..SafeDocument::default()
    };
    doc.blocks = flow(&tree.stack[0].children, 0, &mut doc);
    doc
}

fn history(node: &Node) -> bool {
    node.attr("class").split_ascii_whitespace().any(|class| {
        matches!(
            class,
            "gmail_quote" | "gmail_quote_container" | "yahoo_quoted" | "protonmail_quote"
        )
    }) || node.attr("type").eq_ignore_ascii_case("cite")
}

fn outlook_separator(node: &Node) -> bool {
    ["divRplyFwdMsg", "appendonsend", "replySplit"]
        .iter()
        .any(|marker| node.attr("id").eq_ignore_ascii_case(marker))
}

fn flow(nodes: &[Node], depth: usize, doc: &mut SafeDocument) -> Vec<Block> {
    let mut walker = Flow {
        depth,
        doc,
        blocks: Vec::new(),
        pending: Vec::new(),
    };
    walker.visit(nodes, InlineStyle::default(), None);
    flush(&mut walker.blocks, &mut walker.pending);
    walker.blocks
}

struct Flow<'a> {
    depth: usize,
    doc: &'a mut SafeDocument,
    blocks: Vec<Block>,
    pending: Vec<InlineSpan>,
}

impl Flow<'_> {
    fn visit(&mut self, nodes: &[Node], style: InlineStyle, link: Option<&Link>) {
        for (index, node) in nodes.iter().enumerate() {
            if outlook_separator(node) {
                self.outlook_history(node, &nodes[index + 1..]);
                break;
            }
            self.visit_node(node, style, link);
        }
    }

    fn visit_node(&mut self, node: &Node, style: InlineStyle, link: Option<&Link>) {
        let block = special(node, self.depth, self.doc, style, link);
        let is_table = node.tag == "table";
        let is_container = flow_container(&node.tag);
        if block.is_some() || is_table || is_container {
            flush(&mut self.blocks, &mut self.pending);
        }
        if node.tag != "img" {
            let marker = if node.attr("id").is_empty() {
                node.attr("name")
            } else {
                node.attr("id")
            };
            if !marker.is_empty() {
                self.blocks.push(Block::Anchor(marker.to_owned()));
            }
        }
        if let Some(block) = block {
            self.blocks.push(block);
        } else if is_table {
            table::append(node, self.depth, self.doc, &mut self.blocks);
        } else if is_container {
            self.visit(&node.children, style, link);
            flush(&mut self.blocks, &mut self.pending);
        } else {
            let own = inline::node_link(node);
            let link = own.as_ref().or(link);
            let style = inline::style(node, style);
            inline::append_text(node, style, link, &mut self.pending);
            self.visit(&node.children, style, link);
        }
    }

    fn outlook_history(&mut self, separator: &Node, after: &[Node]) {
        flush(&mut self.blocks, &mut self.pending);
        let quoted = after
            .iter()
            .take_while(|node| !outlook_separator(node))
            .count();
        let depth = self.depth + 1;
        let mut contents = flow(&separator.children, depth, self.doc);
        contents.extend(flow(&after[..quoted], depth, self.doc));
        self.blocks.push(Block::Quote {
            folded: true,
            depth,
            blocks: contents,
        });
        // 后续分隔符与正文合并为同一历史区域，避免线性递归。
        for node in &after[quoted..] {
            self.blocks.extend(flow(&node.children, depth, self.doc));
        }
    }
}

fn flow_container(tag: &str) -> bool {
    matches!(
        tag,
        "address"
            | "article"
            | "aside"
            | "caption"
            | "center"
            | "dd"
            | "div"
            | "dl"
            | "dt"
            | "footer"
            | "header"
            | "main"
            | "p"
            | "section"
            | "tbody"
            | "td"
            | "tfoot"
            | "th"
            | "thead"
            | "tr"
    )
}

fn special(
    node: &Node,
    depth: usize,
    doc: &mut SafeDocument,
    style: InlineStyle,
    link: Option<&Link>,
) -> Option<Block> {
    if node.tag == "blockquote" || history(node) {
        return Some(Block::Quote {
            folded: history(node) || depth > 0,
            depth: depth + 1,
            blocks: flow(&node.children, depth + 1, doc),
        });
    }
    let tag = node.tag.as_str();
    Some(match tag {
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Block::Heading {
            level: tag.as_bytes()[1] - b'0',
            text: inline::children_styled(node, style, link),
        },
        "ul" | "ol" => Block::List {
            start: (tag == "ol").then(|| node.attr("start").parse().unwrap_or(1)),
            items: node
                .children
                .iter()
                .filter(|n| n.tag == "li")
                .map(|n| flow(&n.children, depth, doc))
                .collect(),
        },
        "pre" => {
            let mut code = String::new();
            text_content(node, &mut code);
            Block::CodeBlock(code)
        }
        "hr" => Block::HorizontalRule,
        "img" => image(node),
        _ => return None,
    })
}

fn image(node: &Node) -> Block {
    Block::Image {
        source: source::image(node.attr("src")),
        alt: node.attr("alt").to_owned(),
    }
}

fn text_content(node: &Node, text: &mut String) {
    text.push_str(&node.text);
    if node.tag == "br" {
        text.push('\n');
    }
    for child in &node.children {
        text_content(child, text);
    }
}

pub(super) fn push_paragraph(blocks: &mut Vec<Block>, pending: &mut Vec<InlineSpan>) {
    if pending.iter().all(|span| span.text.trim().is_empty()) {
        pending.clear();
    }
    if !pending.is_empty() {
        blocks.push(Block::Paragraph(std::mem::take(pending)));
    }
}

fn flush(blocks: &mut Vec<Block>, pending: &mut Vec<InlineSpan>) {
    trim_inline_end(pending);
    push_paragraph(blocks, pending);
}
