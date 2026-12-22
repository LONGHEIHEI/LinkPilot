//! Unit tests for Markdown parsing, rendering and QR helpers.

use super::*;

const SAMPLE: &str = r#"# Title

Hello **bold**, *italic*, ~~strike~~ and `code` plus [link](https://linkpilot.com).

> Quote line

- item one
- item two

1. first
2. second

- [x] done
- [ ] todo

```rust
fn main() {}
```

| A | B |
| --- | --- |
| 1 | 2 |

---
"#;

#[test]
fn parses_gfm_blocks() {
    let blocks = parse_markdown(SAMPLE);
    assert!(matches!(blocks[0], MdBlock::Heading(1, _)));
    assert!(blocks
        .iter()
        .any(|block| matches!(block, MdBlock::Quote(_))));
    assert!(blocks
        .iter()
        .any(|block| matches!(block, MdBlock::Code(Some(lang), _) if lang == "rust")));
    let table = blocks
        .iter()
        .find_map(|block| match block {
            MdBlock::Table { header, rows } => Some((header, rows)),
            _ => None,
        })
        .expect("table block");
    assert_eq!(table.0.len(), 2);
    assert_eq!(table.1.len(), 1);
    assert!(blocks.iter().any(|block| matches!(block, MdBlock::Rule)));
}

#[test]
fn inline_markup_and_links_preserved() {
    let blocks = parse_markdown(SAMPLE);
    let MdBlock::Paragraph(inlines) = &blocks[1] else {
        panic!("expected paragraph");
    };
    assert!(inlines.iter().any(|i| matches!(i, MdInline::Strong(_))));
    assert!(inlines.iter().any(|i| matches!(i, MdInline::Emphasis(_))));
    assert!(inlines.iter().any(|i| matches!(i, MdInline::Strike(_))));
    assert!(inlines
        .iter()
        .any(|i| matches!(i, MdInline::Code(c) if c == "code")));
    let link = inlines
        .iter()
        .find_map(|i| match i {
            MdInline::Link { dest, .. } => Some(dest.as_str()),
            _ => None,
        })
        .expect("link");
    assert_eq!(link, "https://linkpilot.com");
    let text = markdown_to_text(SAMPLE);
    assert!(text.contains("Title"));
    assert!(text.contains("item two"));
    assert!(text.contains("1 | 2"));
}

#[test]
fn task_lists_and_soft_breaks() {
    let blocks = parse_markdown("- [x] done\n- [ ] todo\n\nline one\nline two\n");
    let text = markdown_to_text("- [x] done\n- [ ] todo\n");
    assert!(text.contains('☑'));
    assert!(text.contains('☐'));
    let _ = blocks;
    let text = markdown_to_text("line one\nline two\n");
    assert!(text.contains("line one line two"));
}

#[test]
fn html_blocks_and_nested_list_items() {
    let blocks = parse_markdown("<div>raw</div>\n\n- outer\n  - inner\n");
    assert!(blocks
        .iter()
        .any(|block| matches!(block, MdBlock::Html(html) if html.contains("raw"))));
    let text = markdown_to_text("- outer\n  - inner\n");
    assert!(text.contains("outer"));
    assert!(text.contains("inner"));
}

#[test]
fn empty_markdown_is_empty() {
    assert!(parse_markdown("").is_empty());
    assert_eq!(markdown_to_text(""), "");
}
