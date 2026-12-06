//! HTML 行内样式和空白折叠。

use super::{InlineSpan, InlineStyle, Link, Node, source};

pub(super) fn inline_children(node: &Node) -> Vec<InlineSpan> {
    children_styled(node, InlineStyle::default(), None)
}

pub(super) fn children_styled(
    node: &Node,
    style: InlineStyle,
    link: Option<&Link>,
) -> Vec<InlineSpan> {
    let mut out = Vec::new();
    visit(node, style, link, &mut out);
    trim_inline_end(&mut out);
    out
}

fn visit(node: &Node, inherited: InlineStyle, link: Option<&Link>, out: &mut Vec<InlineSpan>) {
    let own = node_link(node);
    let (style, link) = (style(node, inherited), own.as_ref().or(link));
    append_text(node, style, link, out);
    for child in &node.children {
        visit(child, style, link, out);
    }
}

pub(super) fn node_link(node: &Node) -> Option<Link> {
    (node.tag == "a")
        .then(|| source::link(node.attr("href")))
        .flatten()
}

pub(super) fn style(node: &Node, mut style: InlineStyle) -> InlineStyle {
    match node.tag.as_str() {
        "b" | "strong" | "th" => style.bold = true,
        "i" | "em" => style.italic = true,
        "u" => style.underline = true,
        "s" | "strike" | "del" => style.strike = true,
        "code" => style.code = true,
        _ => {}
    }
    style
}

pub(super) fn append_text(
    node: &Node,
    style: InlineStyle,
    link: Option<&Link>,
    out: &mut Vec<InlineSpan>,
) {
    let text = match node.tag.as_str() {
        "br" => {
            trim_inline_end(out);
            "\n".to_owned()
        }
        "img" => node.attr("alt").to_owned(),
        "" => normalize_space(&node.text, out.last().map(|span| span.text.as_str())),
        _ => String::new(),
    };
    if text.is_empty() {
        return;
    }
    if let Some(last) = out
        .last_mut()
        .filter(|span| span.style == style && span.link.as_ref() == link)
    {
        last.text.push_str(&text);
    } else {
        out.push(InlineSpan {
            text,
            style,
            link: link.cloned(),
        });
    }
}

fn normalize_space(text: &str, previous: Option<&str>) -> String {
    let mut normalized = String::new();
    let mut line_start = previous.is_none_or(|s| s.ends_with('\n'));
    let mut space = line_start || previous.is_some_and(|s| s.ends_with(' '));
    for c in text.chars() {
        if c.is_ascii_whitespace() {
            if !space {
                normalized.push(' ');
                space = true;
            }
        } else if !line_start || c != '\u{a0}' {
            normalized.push(c);
            space = false;
            line_start = false;
        }
    }
    normalized
}

pub(super) fn trim_inline_end(spans: &mut Vec<InlineSpan>) {
    while let Some(span) = spans.last_mut() {
        let end = span.text.trim_end_matches([' ', '\u{a0}']).len();
        if end != 0 {
            span.text.truncate(end);
            break;
        }
        spans.pop();
    }
}
