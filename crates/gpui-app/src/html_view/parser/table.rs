//! 将邮件布局容器还原为阅读顺序，并保留紧凑数据表。

use super::{Block, Node, SafeDocument, flow, flow_container, inline_children};

const MAX_ROWS: usize = 64;
const MAX_COLUMNS: usize = 12;
const MAX_COMPACT_CELL_CHARS: usize = 120;

pub(super) fn append(node: &Node, depth: usize, doc: &mut SafeDocument, blocks: &mut Vec<Block>) {
    doc.has_complex_layout = true;
    if is_data_table(node) {
        for caption in node.children.iter().filter(|child| child.tag == "caption") {
            blocks.extend(flow(&caption.children, depth, doc));
        }
        blocks.push(data_table(node));
    } else {
        blocks.extend(flow(&node.children, depth, doc));
    }
}

fn rows(node: &Node) -> impl Iterator<Item = &Node> {
    node.children
        .iter()
        .flat_map(|section| &section.children)
        .filter(|row| row.tag == "tr")
}

fn cells(row: &Node) -> impl Iterator<Item = &Node> {
    row.children
        .iter()
        .filter(|cell| matches!(cell.tag.as_str(), "td" | "th"))
}

fn is_data_table(node: &Node) -> bool {
    if ["presentation", "none"]
        .iter()
        .any(|role| node.attr("role").trim().eq_ignore_ascii_case(role))
    {
        return false;
    }

    let mut has_header = false;
    let mut columns = 0;
    let mut populated_columns = 0;
    for row in rows(node) {
        let mut count = 0;
        let mut populated = 0;
        for cell in cells(row) {
            let mut characters = 0;
            if !cell
                .children
                .iter()
                .all(|child| compact(child, &mut characters))
            {
                return false;
            }
            has_header |= cell.tag == "th";
            count += 1;
            populated += usize::from(characters > 0);
        }
        columns = columns.max(count);
        populated_columns = populated_columns.max(populated);
    }
    populated_columns > 1 || (has_header && columns > 1)
}

fn compact(node: &Node, characters: &mut usize) -> bool {
    if flow_container(&node.tag)
        || matches!(
            node.tag.as_str(),
            "table"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "ul"
                | "ol"
                | "blockquote"
                | "pre"
                | "hr"
                | "img"
        )
    {
        return false;
    }
    *characters += node.text.chars().filter(|c| !c.is_whitespace()).count();
    *characters <= MAX_COMPACT_CELL_CHARS
        && node.children.iter().all(|child| compact(child, characters))
}

fn data_table(node: &Node) -> Block {
    let mut truncated = false;
    let mut data = Vec::new();
    for (index, row) in rows(node).enumerate() {
        if index >= MAX_ROWS {
            truncated = true;
            break;
        }
        let mut values = Vec::new();
        for (column, cell) in cells(row).enumerate() {
            if column >= MAX_COLUMNS {
                truncated = true;
                break;
            }
            truncated |= ["rowspan", "colspan"]
                .iter()
                .any(|a| !matches!(cell.attr(a), "" | "1"));
            values.push(inline_children(cell));
        }
        data.push(values);
    }
    Block::Table {
        rows: data,
        truncated,
    }
}
