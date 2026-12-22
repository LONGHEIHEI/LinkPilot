//! Markdown block/inline model and GFM parser.

use pulldown_cmark::{CodeBlockKind, Event, Options as MdOptions, Parser, Tag, TagEnd};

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
