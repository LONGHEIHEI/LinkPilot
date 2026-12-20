//! Product Markdown / GFM rendering for Release Notes and documentation cards.
//!
//! Adapted from the Phase 0 `linkpilot-poc` Markdown lab: `pulldown-cmark` parses
//! headings, paragraphs, emphasis, strikethrough, links, images, task lists,
//! fenced code, block quotes, lists, GFM tables and rules into a small block
//! model drawn with CPUI `rich_text`, `table` and containers.

use cpui::{Color, Rect, RichTextUi, TableColumn, Ui};
use pulldown_cmark::{CodeBlockKind, Event, Options as MdOptions, Parser, Tag, TagEnd};
use qrcode::QrCode;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MdBlock {
    Heading(u8, Vec<MdInline>),
    Paragraph(Vec<MdInline>),
    Quote(Vec<MdBlock>),
    Code(Option<String>, String),
    List {
        ordered: bool,
        start: u64,
        items: Vec<Vec<MdBlock>>,
    },
    Table {
        header: Vec<Vec<MdInline>>,
        rows: Vec<Vec<Vec<MdInline>>>,
    },
    Rule,
    Html(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MdInline {
    Text(String),
    Code(String),
    Strong(Vec<MdInline>),
    Emphasis(Vec<MdInline>),
    Strike(Vec<MdInline>),
    Link {
        children: Vec<MdInline>,
        dest: String,
    },
    Image {
        children: Vec<MdInline>,
        dest: String,
    },
    Break,
}

enum InlineFrame {
    Strong(Vec<MdInline>),
    Emphasis(Vec<MdInline>),
    Strike(Vec<MdInline>),
    Link {
        children: Vec<MdInline>,
        dest: String,
    },
    Image {
        children: Vec<MdInline>,
        dest: String,
    },
}

impl InlineFrame {
    fn children_mut(&mut self) -> &mut Vec<MdInline> {
        match self {
            InlineFrame::Strong(children)
            | InlineFrame::Emphasis(children)
            | InlineFrame::Strike(children)
            | InlineFrame::Link { children, .. }
            | InlineFrame::Image { children, .. } => children,
        }
    }

    fn into_inline(self) -> MdInline {
        match self {
            InlineFrame::Strong(children) => MdInline::Strong(children),
            InlineFrame::Emphasis(children) => MdInline::Emphasis(children),
            InlineFrame::Strike(children) => MdInline::Strike(children),
            InlineFrame::Link { children, dest } => MdInline::Link { children, dest },
            InlineFrame::Image { children, dest } => MdInline::Image { children, dest },
        }
    }
}

fn push_inline(stack: &mut [InlineFrame], root: &mut Vec<MdInline>, inline: MdInline) {
    if let Some(frame) = stack.last_mut() {
        frame.children_mut().push(inline);
    } else {
        root.push(inline);
    }
}

fn pop_inline(stack: &mut Vec<InlineFrame>, root: &mut Vec<MdInline>) {
    if let Some(frame) = stack.pop() {
        let inline = frame.into_inline();
        push_inline(stack, root, inline);
    }
}

fn parse_inlines_until<'a>(
    events: &[Event<'a>],
    pos: &mut usize,
    mut stop: impl FnMut(&Event<'a>) -> bool,
) -> Vec<MdInline> {
    let mut root: Vec<MdInline> = Vec::new();
    let mut stack: Vec<InlineFrame> = Vec::new();
    while *pos < events.len() {
        if stop(&events[*pos]) {
            break;
        }
        let event = &events[*pos];
        match event {
            Event::Start(Tag::Emphasis) => {
                *pos += 1;
                stack.push(InlineFrame::Emphasis(Vec::new()));
            }
            Event::Start(Tag::Strong) => {
                *pos += 1;
                stack.push(InlineFrame::Strong(Vec::new()));
            }
            Event::Start(Tag::Strikethrough) => {
                *pos += 1;
                stack.push(InlineFrame::Strike(Vec::new()));
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                let dest = dest_url.to_string();
                *pos += 1;
                stack.push(InlineFrame::Link {
                    children: Vec::new(),
                    dest,
                });
            }
            Event::Start(Tag::Image { dest_url, .. }) => {
                let dest = dest_url.to_string();
                *pos += 1;
                stack.push(InlineFrame::Image {
                    children: Vec::new(),
                    dest,
                });
            }
            Event::End(TagEnd::Emphasis)
            | Event::End(TagEnd::Strong)
            | Event::End(TagEnd::Strikethrough)
            | Event::End(TagEnd::Link)
            | Event::End(TagEnd::Image) => {
                *pos += 1;
                pop_inline(&mut stack, &mut root);
            }
            Event::Text(text) => {
                *pos += 1;
                push_inline(&mut stack, &mut root, MdInline::Text(text.to_string()));
            }
            Event::Code(code) => {
                *pos += 1;
                push_inline(&mut stack, &mut root, MdInline::Code(code.to_string()));
            }
            Event::Html(html) | Event::InlineHtml(html) => {
                *pos += 1;
                push_inline(&mut stack, &mut root, MdInline::Text(html.to_string()));
            }
            Event::SoftBreak => {
                *pos += 1;
                push_inline(&mut stack, &mut root, MdInline::Text(" ".into()));
            }
            Event::HardBreak => {
                *pos += 1;
                push_inline(&mut stack, &mut root, MdInline::Break);
            }
            Event::TaskListMarker(checked) => {
                *pos += 1;
                push_inline(
                    &mut stack,
                    &mut root,
                    MdInline::Text(if *checked {
                        "☑ ".into()
                    } else {
                        "☐ ".into()
                    }),
                );
            }
            Event::FootnoteReference(name) => {
                *pos += 1;
                push_inline(&mut stack, &mut root, MdInline::Text(format!("[{name}]")));
            }
            Event::Rule => {
                *pos += 1;
                push_inline(&mut stack, &mut root, MdInline::Text(" — ".into()));
            }
            _ => {
                *pos += 1;
            }
        }
    }
    root
}

fn parse_blocks<'a>(events: &[Event<'a>], pos: &mut usize) -> Vec<MdBlock> {
    let mut blocks: Vec<MdBlock> = Vec::new();
    while *pos < events.len() {
        match &events[*pos] {
            Event::Start(Tag::Paragraph) => {
                *pos += 1;
                let inlines = parse_inlines_until(events, pos, |event| {
                    matches!(event, Event::End(TagEnd::Paragraph))
                });
                if *pos < events.len() {
                    *pos += 1;
                }
                blocks.push(MdBlock::Paragraph(inlines));
            }
            Event::Start(Tag::Heading { level, .. }) => {
                let level_num = match level {
                    pulldown_cmark::HeadingLevel::H1 => 1,
                    pulldown_cmark::HeadingLevel::H2 => 2,
                    pulldown_cmark::HeadingLevel::H3 => 3,
                    pulldown_cmark::HeadingLevel::H4 => 4,
                    pulldown_cmark::HeadingLevel::H5 => 5,
                    pulldown_cmark::HeadingLevel::H6 => 6,
                };
                *pos += 1;
                let inlines = parse_inlines_until(events, pos, |event| {
                    matches!(event, Event::End(TagEnd::Heading(_)))
                });
                if *pos < events.len() {
                    *pos += 1;
                }
                blocks.push(MdBlock::Heading(level_num, inlines));
            }
            Event::Start(Tag::BlockQuote(_)) => {
                *pos += 1;
                let inner = parse_blocks(events, pos);
                blocks.push(MdBlock::Quote(inner));
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_string()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
                *pos += 1;
                let mut text = String::new();
                while *pos < events.len() {
                    match &events[*pos] {
                        Event::Text(chunk) => {
                            text.push_str(chunk);
                            *pos += 1;
                        }
                        Event::End(TagEnd::CodeBlock) => {
                            *pos += 1;
                            break;
                        }
                        _ => *pos += 1,
                    }
                }
                blocks.push(MdBlock::Code(
                    if lang.is_empty() { None } else { Some(lang) },
                    text.trim_end_matches('\n').to_string(),
                ));
            }
            Event::Start(Tag::List(start)) => {
                let ordered = start.is_some();
                let start_num = start.unwrap_or(1);
                *pos += 1;
                let mut items: Vec<Vec<MdBlock>> = Vec::new();
                while *pos < events.len() {
                    match &events[*pos] {
                        Event::Start(Tag::Item) => {
                            *pos += 1;
                            let item = parse_blocks(events, pos);
                            items.push(item);
                        }
                        Event::End(TagEnd::List(_)) => {
                            *pos += 1;
                            break;
                        }
                        _ => *pos += 1,
                    }
                }
                blocks.push(MdBlock::List {
                    ordered,
                    start: start_num,
                    items,
                });
            }
            Event::Start(Tag::Table(_)) => {
                *pos += 1;
                let mut header: Vec<Vec<MdInline>> = Vec::new();
                let mut rows: Vec<Vec<Vec<MdInline>>> = Vec::new();
                let mut current_row: Vec<Vec<MdInline>> = Vec::new();
                let mut in_head = false;
                while *pos < events.len() {
                    match &events[*pos] {
                        Event::Start(Tag::TableHead) => {
                            in_head = true;
                            *pos += 1;
                        }
                        Event::End(TagEnd::TableHead) => {
                            if !current_row.is_empty() {
                                header = std::mem::take(&mut current_row);
                            }
                            in_head = false;
                            *pos += 1;
                        }
                        Event::Start(Tag::TableRow) => {
                            current_row.clear();
                            *pos += 1;
                        }
                        Event::End(TagEnd::TableRow) => {
                            let row = std::mem::take(&mut current_row);
                            if in_head {
                                header = row;
                            } else {
                                rows.push(row);
                            }
                            *pos += 1;
                        }
                        Event::Start(Tag::TableCell) => {
                            *pos += 1;
                            let inlines = parse_inlines_until(events, pos, |event| {
                                matches!(event, Event::End(TagEnd::TableCell))
                            });
                            if *pos < events.len() {
                                *pos += 1;
                            }
                            current_row.push(inlines);
                        }
                        Event::End(TagEnd::Table) => {
                            *pos += 1;
                            break;
                        }
                        _ => *pos += 1,
                    }
                }
                blocks.push(MdBlock::Table { header, rows });
            }
            Event::Start(Tag::HtmlBlock) => {
                *pos += 1;
                let mut html = String::new();
                while *pos < events.len() {
                    match &events[*pos] {
                        Event::Text(chunk) | Event::Html(chunk) | Event::InlineHtml(chunk) => {
                            html.push_str(chunk);
                            *pos += 1;
                        }
                        Event::End(TagEnd::HtmlBlock) => {
                            *pos += 1;
                            break;
                        }
                        _ => *pos += 1,
                    }
                }
                blocks.push(MdBlock::Html(html.trim().to_string()));
            }
            Event::Rule => {
                *pos += 1;
                blocks.push(MdBlock::Rule);
            }
            Event::Text(_)
            | Event::Code(_)
            | Event::InlineHtml(_)
            | Event::SoftBreak
            | Event::HardBreak
            | Event::TaskListMarker(_)
            | Event::Start(
                Tag::Emphasis
                | Tag::Strong
                | Tag::Strikethrough
                | Tag::Link { .. }
                | Tag::Image { .. },
            ) => {
                // Tight list items have no paragraph wrapper; collect the run as a paragraph.
                let inlines = parse_inlines_until(events, pos, |event| {
                    matches!(
                        event,
                        Event::End(
                            TagEnd::Item
                                | TagEnd::List(_)
                                | TagEnd::BlockQuote(_)
                                | TagEnd::Table
                                | TagEnd::TableHead
                                | TagEnd::TableRow
                                | TagEnd::TableCell
                                | TagEnd::HtmlBlock
                        ) | Event::Start(
                            Tag::Paragraph
                                | Tag::Heading { .. }
                                | Tag::BlockQuote(_)
                                | Tag::CodeBlock(_)
                                | Tag::List(_)
                                | Tag::Item
                                | Tag::Table(_)
                                | Tag::HtmlBlock
                                | Tag::FootnoteDefinition(_)
                        )
                    )
                });
                if !inlines.is_empty() {
                    blocks.push(MdBlock::Paragraph(inlines));
                }
            }
            Event::End(_) => {
                *pos += 1;
                break;
            }
            _ => {
                *pos += 1;
            }
        }
    }
    blocks
}

pub fn parse_markdown(source: &str) -> Vec<MdBlock> {
    let mut options = MdOptions::empty();
    options.insert(MdOptions::ENABLE_TABLES);
    options.insert(MdOptions::ENABLE_STRIKETHROUGH);
    options.insert(MdOptions::ENABLE_TASKLISTS);
    let events: Vec<Event<'_>> = Parser::new_ext(source, options).collect();
    let mut pos = 0usize;
    parse_blocks(&events, &mut pos)
}

pub fn plain_text(inlines: &[MdInline]) -> String {
    let mut out = String::new();
    for inline in inlines {
        match inline {
            MdInline::Text(text) | MdInline::Code(text) => out.push_str(text),
            MdInline::Strong(children)
            | MdInline::Emphasis(children)
            | MdInline::Strike(children) => out.push_str(&plain_text(children)),
            MdInline::Link { children, .. } => out.push_str(&plain_text(children)),
            MdInline::Image { children, .. } => {
                out.push('[');
                out.push_str(&plain_text(children));
                out.push(']');
            }
            MdInline::Break => out.push('\n'),
        }
    }
    out
}

/// Plain-text flattening of a whole Markdown document (used by tests and previews).
#[cfg(test)]
pub fn markdown_to_text(source: &str) -> String {
    fn walk(blocks: &[MdBlock], out: &mut String) {
        for block in blocks {
            match block {
                MdBlock::Heading(_, inlines) | MdBlock::Paragraph(inlines) => {
                    out.push_str(&plain_text(inlines));
                    out.push('\n');
                }
                MdBlock::Quote(inner) => walk(inner, out),
                MdBlock::Code(_, code) => {
                    out.push_str(code);
                    out.push('\n');
                }
                MdBlock::List { items, .. } => {
                    for item in items {
                        walk(item, out);
                    }
                }
                MdBlock::Table { header, rows } => {
                    out.push_str(
                        &header
                            .iter()
                            .map(|cell| plain_text(cell))
                            .collect::<Vec<_>>()
                            .join(" | "),
                    );
                    out.push('\n');
                    for row in rows {
                        out.push_str(
                            &row.iter()
                                .map(|cell| plain_text(cell))
                                .collect::<Vec<_>>()
                                .join(" | "),
                        );
                        out.push('\n');
                    }
                }
                MdBlock::Rule => out.push_str("---\n"),
                MdBlock::Html(html) => {
                    out.push_str(html);
                    out.push('\n');
                }
            }
        }
    }
    let mut out = String::new();
    walk(&parse_markdown(source), &mut out);
    out
}

#[derive(Clone, Copy, Default)]
struct InlineStyle {
    bold: bool,
    italic: bool,
    strike: bool,
}

fn render_inline_runs(t: &mut RichTextUi<'_, '_, ()>, inlines: &[MdInline], style: InlineStyle) {
    for inline in inlines {
        match inline {
            MdInline::Text(text) => {
                let run = t.text(text);
                let run = if style.bold { run.font_bold() } else { run };
                let run = if style.italic { run.italic() } else { run };
                let run = if style.strike {
                    run.line_through()
                } else {
                    run
                };
                let _ = run;
            }
            MdInline::Code(code) => {
                let run = t.code(code);
                let run = if style.bold { run.font_bold() } else { run };
                let run = if style.italic { run.italic() } else { run };
                let run = if style.strike {
                    run.line_through()
                } else {
                    run
                };
                let _ = run;
            }
            MdInline::Strong(children) => render_inline_runs(
                t,
                children,
                InlineStyle {
                    bold: true,
                    ..style
                },
            ),
            MdInline::Emphasis(children) => render_inline_runs(
                t,
                children,
                InlineStyle {
                    italic: true,
                    ..style
                },
            ),
            MdInline::Strike(children) => render_inline_runs(
                t,
                children,
                InlineStyle {
                    strike: true,
                    ..style
                },
            ),
            MdInline::Link { children, dest } => {
                let label = plain_text(children);
                let run = t.link(label, ());
                let run = if style.bold { run.font_bold() } else { run };
                let run = if style.italic { run.italic() } else { run };
                let run = if style.strike {
                    run.line_through()
                } else {
                    run
                };
                let _ = run;
                let _ = dest;
            }
            MdInline::Image { children, dest } => {
                let alt = plain_text(children);
                let run = t.text(format!("[image: {alt} → {dest}]")).muted();
                let _ = run;
            }
            MdInline::Break => {
                let run = t.text("\n");
                let _ = run;
            }
        }
    }
}

fn render_rich_paragraph(ui: &mut Ui<'_>, inlines: &[MdInline], style: InlineStyle) {
    ui.rich_text::<()>(|t| render_inline_runs(t, inlines, style))
        .w_fill()
        .selectable();
}

pub fn render_markdown_blocks(ui: &mut Ui<'_>, blocks: &[MdBlock]) {
    for block in blocks {
        match block {
            MdBlock::Heading(level, inlines) => {
                let size = match level {
                    1 => 22.0,
                    2 => 18.0,
                    3 => 15.0,
                    _ => 14.0,
                };
                ui.rich_text::<()>(|t| {
                    render_inline_runs(
                        t,
                        inlines,
                        InlineStyle {
                            bold: true,
                            ..InlineStyle::default()
                        },
                    )
                })
                .text_size(size)
                .w_fill()
                .selectable();
            }
            MdBlock::Paragraph(inlines) => {
                render_rich_paragraph(ui, inlines, InlineStyle::default())
            }
            MdBlock::Quote(inner) => {
                ui.column()
                    .w_fill()
                    .p(10)
                    .gap(6)
                    .rounded_md()
                    .bg_muted()
                    .children(|ui| render_markdown_blocks(ui, inner));
            }
            MdBlock::Code(lang, code) => {
                ui.column()
                    .w_fill()
                    .p(10)
                    .gap(4)
                    .rounded_md()
                    .bg_muted()
                    .children(|ui| {
                        if let Some(lang) = lang {
                            ui.text(lang).text_sm().mono().muted();
                        }
                        ui.text(code).mono().text_sm().selectable().w_fill();
                    });
            }
            MdBlock::List {
                ordered,
                start,
                items,
            } => {
                ui.column().w_fill().gap(6).pl(4).children(|ui| {
                    for (index, item_blocks) in items.iter().enumerate() {
                        let marker = if *ordered {
                            format!("{}.", start + index as u64)
                        } else {
                            "•".to_string()
                        };
                        ui.row().w_fill().gap(8).items_start().children(|ui| {
                            ui.text(marker).muted().w(26);
                            ui.column()
                                .w_fill()
                                .gap(4)
                                .children(|ui| render_markdown_blocks(ui, item_blocks));
                        });
                    }
                });
            }
            MdBlock::Table { header, rows } => {
                let columns = header
                    .len()
                    .max(rows.iter().map(Vec::len).max().unwrap_or(0))
                    .max(1);
                let titles: Vec<String> = (0..columns)
                    .map(|index| {
                        header
                            .get(index)
                            .map(|cell| plain_text(cell))
                            .unwrap_or_default()
                    })
                    .collect();
                let cols: Vec<TableColumn<'_>> = titles
                    .iter()
                    .enumerate()
                    .map(|(index, title)| {
                        if index == 0 {
                            TableColumn::new(title).w(170)
                        } else {
                            TableColumn::new(title).w_fill()
                        }
                    })
                    .collect();
                ui.table(&cols, rows.len()).h(170).show(|row, row_index| {
                    let current = &rows[row_index];
                    for column in 0..columns {
                        let cell = current.get(column).cloned().unwrap_or_default();
                        row.cell(|ui| {
                            render_rich_paragraph(ui, &cell, InlineStyle::default());
                        });
                    }
                });
            }
            MdBlock::Rule => {
                ui.separator();
            }
            MdBlock::Html(html) => {
                ui.text(html).mono().text_sm().muted().selectable().w_fill();
            }
        }
    }
}

/// Parses and renders GFM Markdown directly into the given CPUI container.
pub fn render_markdown(ui: &mut Ui<'_>, source: &str) {
    let blocks = parse_markdown(source);
    ui.column()
        .w_fill()
        .gap(8)
        .children(|ui| render_markdown_blocks(ui, &blocks));
}

/// Summary of a generated QR code for badges and tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrSummary {
    pub modules: usize,
    pub dark_modules: usize,
    pub bytes: usize,
}

/// Draws `text` as a QR code on a CPUI canvas of `side` logical pixels.
///
/// Returns module statistics on success; empty or oversized input yields an
/// error string that the caller can show in an alert.
pub fn draw_qr(ui: &mut Ui<'_>, text: &str, side: f32) -> Result<QrSummary, String> {
    if text.trim().is_empty() {
        return Err("QR input is empty".into());
    }
    let code = QrCode::new(text.as_bytes()).map_err(|error| format!("qrcode error: {error:?}"))?;
    let width = code.width();
    let colors = code.to_colors();
    let dark_modules = colors
        .iter()
        .filter(|color| matches!(color, qrcode::Color::Dark))
        .count();
    ui.canvas(side, side).paint(|p| {
        let (w, h) = p.size();
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let pixel_side = w.min(h);
        let padding = pixel_side * 0.07;
        let module = (pixel_side - padding * 2.0) / width as f32;
        let qr_light = Color::hex(crate::design::QR_LIGHT);
        let qr_dark = Color::hex(crate::design::QR_DARK);
        p.rounded(
            Rect::new(0.0, 0.0, w, h),
            crate::design::QR_RADIUS,
            qr_light,
        );
        let dark = qr_dark;
        for (index, color) in colors.iter().enumerate() {
            if !matches!(color, qrcode::Color::Dark) {
                continue;
            }
            let x = index % width;
            let y = index / width;
            let rect = Rect::new(
                padding + x as f32 * module,
                padding + y as f32 * module,
                module + 0.25,
                module + 0.25,
            );
            p.rect(rect, dark);
        }
    });
    Ok(QrSummary {
        modules: width,
        dark_modules,
        bytes: text.len(),
    })
}

#[cfg(test)]
mod tests {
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
}
