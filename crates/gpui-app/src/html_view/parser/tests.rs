use super::parse_html;
use crate::html_view::{Block, InlineSpan};

fn text(spans: &[InlineSpan]) -> String {
    spans.iter().map(|span| span.text.as_str()).collect()
}

fn paragraphs(blocks: &[Block]) -> Vec<String> {
    blocks
        .iter()
        .map(|block| match block {
            Block::Paragraph(spans) => text(spans),
            other => panic!("应为流式段落，实际为 {other:?}"),
        })
        .collect()
}

#[test]
fn meta_style_layout_preserves_the_reading_order() {
    let doc = parse_html(
        r#"<table><tr><td><table role="Presentation">
          <tr><td>Hi,</td><td>Account update</td></tr></table>
          <table><tr><td><p>We've published changes.</p></td>
          <td><div>Review the update.</div></td></tr></table>
        </td><td>&nbsp;</td></tr></table>"#,
    );
    assert!(doc.has_complex_layout());
    assert_eq!(
        paragraphs(doc.blocks()),
        [
            "Hi,",
            "Account update",
            "We've published changes.",
            "Review the update."
        ]
    );
}

#[test]
fn hidden_preheader_and_descendants_are_removed_before_flow() {
    for attributes in [
        "hidden",
        "style='display:none; max-height:0; font-size:0'",
        "style=' DISPLAY : NoNe !IMPORTANT '",
        "style='Visibility : Hidden'",
        "style='opacity : 0.0'",
        "style='max-height : 0px'",
        "style='font-size : 0'",
        "style='MSO-HIDE : ALL'",
    ] {
        let doc = parse_html(&format!(
            "<div {attributes}>updated<span> today</span><img src='https://example.org/p.png'></div>Hi,<div>We've published changes.</div>"
        ));
        assert_eq!(
            paragraphs(doc.blocks()),
            ["Hi,", "We've published changes."]
        );
        assert_eq!(doc.blocked_remote_images(), 0);
    }
    let doc = parse_html("<div style='opacity:0.5; font-size:0.9em'>Visible</div>");
    assert_eq!(paragraphs(doc.blocks()), ["Visible"]);
}

#[test]
fn whitespace_collapses_across_spans_without_joining_blocks() {
    let doc = parse_html(
        "<div>\r\n\t&nbsp;&nbsp;   Hi,<br>  <strong> We've\n\t  </strong> published<!-- -->  <i>changes.</i><em>  </em></div>\n<div>Details</div>",
    );
    assert_eq!(
        paragraphs(doc.blocks()),
        ["Hi,\nWe've published changes.", "Details"]
    );
    let doc = parse_html("<pre>  keep\n    indent</pre>");
    assert!(matches!(doc.blocks(), [Block::CodeBlock(code)] if code == "  keep\n    indent"));
}

#[test]
fn compact_data_tables_keep_headers_cells_and_order() {
    let doc = parse_html(
        "<table><tr><th> Plan </th><th> Price </th></tr><tr><td> Basic </td><td> 10 </td></tr></table><table><tr><td> A </td><td> B </td></tr></table>",
    );
    let [
        Block::Table {
            rows,
            truncated: false,
        },
        Block::Table {
            rows: without_headers,
            ..
        },
    ] = doc.blocks()
    else {
        panic!("紧凑的多列数据应保留为表格：{:?}", doc.blocks());
    };
    assert!(rows[0][0][0].style.bold);
    assert_eq!(
        rows[0].iter().map(|cell| text(cell)).collect::<Vec<_>>(),
        ["Plan", "Price"]
    );
    assert_eq!(
        rows[1].iter().map(|cell| text(cell)).collect::<Vec<_>>(),
        ["Basic", "10"]
    );
    assert_eq!(without_headers[0].len(), 2);
}

#[test]
fn layout_cells_keep_blocks_inside_link_wrappers() {
    let doc = parse_html(
        r#"<table role="none"><tr><td><a href="https://example.org/">
            <div>First</div><div>Second</div></a></td><td>Third</td></tr></table>"#,
    );
    assert_eq!(paragraphs(doc.blocks()), ["First", "Second", "Third"]);
    assert_eq!(doc.links().count(), 2);
}
