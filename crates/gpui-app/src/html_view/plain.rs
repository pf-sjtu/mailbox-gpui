//! 纯文本引用和自动链接。

use super::{
    Block, InlineSpan, Link, SafeDocument,
    parser::{MAX_DEPTH, MAX_NODES, push_paragraph as flush},
    source,
};

/// 处理纯文本段落、分层引用以及 HTTP(S) 和 mailto 自动链接。
#[must_use]
pub fn parse_plain_text(raw: &str) -> SafeDocument {
    let input = source::bounded(raw);
    let lines: Vec<_> = input.lines().take(MAX_NODES + 1).collect();
    SafeDocument {
        blocks: plain_flow(&lines[..lines.len().min(MAX_NODES)], 0),
        truncated: input.len() != raw.len() || lines.len() > MAX_NODES,
        ..SafeDocument::default()
    }
}

fn plain_flow(lines: &[&str], depth: usize) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut pending = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        if depth < MAX_DEPTH && line.starts_with('>') {
            flush(&mut blocks, &mut pending);
            let quote: Vec<_> = lines[index..]
                .iter()
                .map_while(|line| {
                    let body = line.strip_prefix('>')?;
                    Some(body.strip_prefix(' ').unwrap_or(body))
                })
                .collect();
            index += quote.len();
            blocks.push(Block::Quote {
                depth: depth + 1,
                folded: true,
                blocks: plain_flow(&quote, depth + 1),
            });
            continue;
        }
        if line.trim().is_empty() {
            flush(&mut blocks, &mut pending);
        } else {
            if !pending.is_empty() {
                pending.push(InlineSpan {
                    text: "\n".into(),
                    ..InlineSpan::default()
                });
            }
            plain_spans(line, &mut pending);
        }
        index += 1;
    }
    flush(&mut blocks, &mut pending);
    blocks
}

fn plain_spans(line: &str, out: &mut Vec<InlineSpan>) {
    let mut rest = line;
    while let Some(start) = ["https://", "http://", "mailto:"]
        .iter()
        .filter_map(|prefix| rest.find(prefix))
        .min()
    {
        plain_span(&rest[..start], None, out);
        rest = &rest[start..];
        let limit = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"'))
            .unwrap_or(rest.len());
        let url = rest[..limit]
            .trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '。', '，', '）']);
        plain_span(url, source::link(url), out);
        plain_span(&rest[url.len()..limit], None, out);
        rest = &rest[limit..];
    }
    plain_span(rest, None, out);
}

fn plain_span(text: &str, link: Option<Link>, out: &mut Vec<InlineSpan>) {
    if !text.is_empty() {
        out.push(InlineSpan {
            text: text.to_owned(),
            link,
            ..InlineSpan::default()
        });
    }
}
