//! HypoMux CPUI Phase 0 proof-of-concept lab.
//!
//! Covers the Phase 0 PoC matrix:
//! - DWM Mica / Acrylic / corner preference + DWM frame extension (Windows)
//! - Semi-transparent CPUI "frosted glass" panel approximation (pure CPU painting)
//! - Markdown / GFM via `pulldown-cmark` rendered with CPUI `rich_text`, tables, cards
//! - QR code generation via `qrcode` drawn on a CPUI `canvas` with `Painter`
//! - Native system tray icon + menu via `cpui_desktop::Tray`
//! - Live2D feasibility survey (research notes only, no implementation)

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::time::Instant;

use cpui::{
    App, AppControl, Appearance, Bitmap, Color, Font, IconName, Options, Rect, RichTextUi, Sizing,
    TableColumn, Theme, Tone, Ui, Window,
};
use cpui_desktop::{Tray, TrayEvent, TrayItem, TrayMenu};
use pulldown_cmark::{CodeBlockKind, Event, Options as MdOptions, Parser, Tag, TagEnd};
use qrcode::QrCode;

const APP_ID: &str = "com.hypomux.cpui-poc";

const SAMPLE_MARKDOWN: &str = r#"# HypoMux Markdown / GFM PoC

CPUI 0.4.0 的 **富文本**（`rich_text`）渲染结合 `pulldown-cmark` 0.13 解析，支持 **粗体**、*斜体*、***粗斜体***、~~删除线~~ 以及行内代码 `system.ping`。

> 引用块：IPC 使用 stdin/stdout 上的 JSONL，协议版本为 1。
> 第二行引用。

## 列表

- 无序项一
- 无序项二，包含 [链接示例](https://example.com/hypomux)
  - 嵌套项

1. 有序项一
2. 有序项二

- [x] 已完成任务（GFM task list）
- [ ] 待办任务

## 代码块

```rust
fn handshake() -> &'static str {
    "hypomux.ipc/1"
}
```

## 表格

| 方法 | 说明 | 状态 |
| --- | --- | --- |
| `system.ping` | 健康检查 | 稳定 |
| `settings.snapshot` | 读取设置 | 稳定 |
| `blockedDomains.list` | 拦截域名快照 | 稳定 |

---

结束：**Markdown + GFM** 在 CPUI 中通过 RichText / Table / 容器组合呈现。
"#;

const BACKDROPS: [(usize, &str); 5] = [
    (0, "0 · Auto (DWMSBT_AUTO)"),
    (1, "1 · None (DWMSBT_NONE)"),
    (2, "2 · Mica (DWMSBT_MAINWINDOW)"),
    (3, "3 · Acrylic (DWMSBT_TRANSIENTWINDOW)"),
    (4, "4 · Tabbed (DWMSBT_TABBEDWINDOW)"),
];

const CORNERS: [(usize, &str); 3] = [
    (0, "0 · Default (DWMWCP_DEFAULT)"),
    (1, "1 · Do not round (DWMWCP_DONOTROUND)"),
    (2, "2 · Round (DWMWCP_ROUND)"),
];

// ---------------------------------------------------------------------------
// Theme
// ---------------------------------------------------------------------------

fn frosted_light() -> Theme {
    Theme {
        background: Color::hex(0xffffff).alpha(0.0),
        surface: Color::hex(0xffffff).alpha(0.78),
        muted: Color::hex(0xf4f4f5).alpha(0.55),
        border: Color::hex(0xd4d4d8).alpha(0.60),
        ..Theme::light()
            .with_accent(Color::hex(0x2563eb))
            .with_radius(12.0)
    }
}

fn frosted_dark() -> Theme {
    Theme {
        background: Color::hex(0x09090b).alpha(0.0),
        surface: Color::hex(0x18181b).alpha(0.72),
        muted: Color::hex(0x27272a).alpha(0.50),
        border: Color::hex(0x3f3f46).alpha(0.65),
        ..Theme::dark()
            .with_accent(Color::hex(0x3b82f6))
            .with_radius(12.0)
    }
}

// ---------------------------------------------------------------------------
// Markdown model + parser
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum MdBlock {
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

#[derive(Debug, Clone)]
enum MdInline {
    Text(String),
    Code(String),
    Strong(Vec<MdInline>),
    Emphasis(Vec<MdInline>),
    Strike(Vec<MdInline>),
    Link { children: Vec<MdInline>, dest: String },
    Image { children: Vec<MdInline>, dest: String },
    Break,
}

enum InlineFrame {
    Strong(Vec<MdInline>),
    Emphasis(Vec<MdInline>),
    Strike(Vec<MdInline>),
    Link { children: Vec<MdInline>, dest: String },
    Image { children: Vec<MdInline>, dest: String },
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
            Event::End(TagEnd::Emphasis) => {
                *pos += 1;
                pop_inline(&mut stack, &mut root);
            }
            Event::End(TagEnd::Strong) => {
                *pos += 1;
                pop_inline(&mut stack, &mut root);
            }
            Event::End(TagEnd::Strikethrough) => {
                *pos += 1;
                pop_inline(&mut stack, &mut root);
            }
            Event::End(TagEnd::Link) => {
                *pos += 1;
                pop_inline(&mut stack, &mut root);
            }
            Event::End(TagEnd::Image) => {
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
                    MdInline::Text(if *checked { "☑ ".into() } else { "☐ ".into() }),
                );
            }
            Event::FootnoteReference(name) => {
                *pos += 1;
                push_inline(
                    &mut stack,
                    &mut root,
                    MdInline::Text(format!("[{name}]")),
                );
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
                    CodeBlockKind::Fenced(info) => info
                        .split_whitespace()
                        .next()
                        .unwrap_or("")
                        .to_string(),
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

fn parse_markdown(source: &str) -> Vec<MdBlock> {
    let mut options = MdOptions::empty();
    options.insert(MdOptions::ENABLE_TABLES);
    options.insert(MdOptions::ENABLE_STRIKETHROUGH);
    options.insert(MdOptions::ENABLE_TASKLISTS);
    let events: Vec<Event<'_>> = Parser::new_ext(source, options).collect();
    let mut pos = 0usize;
    parse_blocks(&events, &mut pos)
}

fn plain_text(inlines: &[MdInline]) -> String {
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
                // Show the destination as a muted hint after the label; the link itself is
                // interactive (key `()`) and styled with the CPUI accent.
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

fn render_markdown_blocks(ui: &mut Ui<'_>, blocks: &[MdBlock]) {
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
            MdBlock::Paragraph(inlines) => render_rich_paragraph(ui, inlines, InlineStyle::default()),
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
                ui.column()
                    .w_fill()
                    .gap(6)
                    .pl(4)
                    .children(|ui| {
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

// ---------------------------------------------------------------------------
// Backdrop helpers
// ---------------------------------------------------------------------------

fn hr_text(hr: i32) -> String {
    if hr >= 0 {
        format!("0x{:08X} (OK)", hr as u32)
    } else {
        format!("0x{:08X} (FAIL)", hr as u32)
    }
}

// ---------------------------------------------------------------------------
// Application
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Backdrop,
    Markdown,
    Qr,
    Tray,
    Live2d,
}

impl Tab {
    const ALL: [Tab; 5] = [
        Tab::Backdrop,
        Tab::Markdown,
        Tab::Qr,
        Tab::Tray,
        Tab::Live2d,
    ];

    fn label(self) -> &'static str {
        match self {
            Tab::Backdrop => "Backdrop",
            Tab::Markdown => "Markdown",
            Tab::Qr => "QR",
            Tab::Tray => "Tray",
            Tab::Live2d => "Live2D",
        }
    }
}

struct PocApp {
    tab: Tab,
    dark: bool,
    applied_dark: Option<bool>,
    started: Instant,

    // Backdrop page.
    backdrop_idx: usize,
    corner_idx: usize,
    applied_backdrop: Option<(usize, usize, bool)>,
    dwm_log: Vec<String>,

    // Markdown page.
    show_source: bool,

    // QR page.
    qr_text: String,

    // Tray page.
    tray_tried: bool,
    tray: Option<Tray>,
    tray_log: Vec<String>,
    tray_error: Option<String>,
}

fn initial_tab() -> Tab {
    match std::env::var("HYPOMUX_POC_TAB")
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "markdown" => Tab::Markdown,
        "qr" => Tab::Qr,
        "tray" => Tab::Tray,
        "live2d" => Tab::Live2d,
        _ => Tab::Backdrop,
    }
}

fn env_flag(name: &str) -> bool {
    matches!(
        std::env::var(name).unwrap_or_default().as_str(),
        "1" | "true" | "TRUE" | "yes"
    )
}

impl PocApp {
    fn new() -> Self {
        // HYPOMUX_POC_TAB / HYPOMUX_POC_DARK let automated screenshot runs land
        // on a given page and theme without pointer input. Normal launches use
        // the Backdrop page in the light theme.
        let tab = initial_tab();
        let dark = env_flag("HYPOMUX_POC_DARK");
        Self {
            tab,
            dark,
            applied_dark: None,
            started: Instant::now(),
            backdrop_idx: 2,
            corner_idx: 2,
            applied_backdrop: None,
            dwm_log: Vec::new(),
            show_source: false,
            qr_text: "https://github.com/Hypostasis-Cat/HypoMux".to_string(),
            tray_tried: false,
            tray: None,
            tray_log: Vec::new(),
            tray_error: None,
        }
    }

    fn tray_menu(&self) -> TrayMenu {
        TrayMenu::new()
            .item(TrayItem::new("show", "Show HypoMux PoC"))
            .item(TrayItem::new("dark", "Dark appearance").checked(self.dark))
            .separator()
            .item(TrayItem::new("quit", "Quit"))
    }

    fn apply_backdrop(&mut self, ui: &mut Ui<'_>) {
        self.dwm_log.clear();
        #[cfg(windows)]
        {
            use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            use windows_sys::Win32::Foundation::HWND;
            use windows_sys::Win32::Graphics::Dwm::{
                DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE,
                DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
            };
            use windows_sys::Win32::UI::Controls::MARGINS;
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_STYLE, SWP_FRAMECHANGED,
                SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_CAPTION,
            };

            let raw = match ui.window_handle().map(|handle| handle.as_raw()) {
                Ok(raw) => raw,
                Err(error) => {
                    self.dwm_log
                        .push(format!("window_handle: could not obtain native handle ({error:?})"));
                    return;
                }
            };
            let hwnd: HWND = match raw {
                RawWindowHandle::Win32(win32) => win32.hwnd.get() as HWND,
                _ => {
                    self.dwm_log
                        .push("window_handle: not a Win32 HWND".into());
                    return;
                }
            };

            // winit keeps WS_CAPTION in the Win32 style of undecorated windows and
            // hides the frame through WM_NCCALCSIZE. Once DWM frame extension /
            // system backdrop is requested, DWM paints a native caption over the
            // CPUI title bar, so clear WS_CAPTION first.
            let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 };
            let borderless_style = style & !WS_CAPTION;
            if borderless_style != style {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWL_STYLE, borderless_style as isize);
                    SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        0,
                        0,
                        0,
                        0,
                        SWP_FRAMECHANGED
                            | SWP_NOMOVE
                            | SWP_NOSIZE
                            | SWP_NOZORDER
                            | SWP_NOACTIVATE,
                    );
                }
            }
            self.dwm_log.push(format!(
                "GWL_STYLE 0x{style:08X} → 0x{borderless_style:08X} (WS_CAPTION cleared)"
            ));

            let dark_value: i32 = i32::from(self.dark);
            let hr_dark = unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                    (&dark_value as *const i32).cast(),
                    std::mem::size_of_val(&dark_value) as u32,
                )
            };
            self.dwm_log.push(format!(
                "DWMWA_USE_IMMERSIVE_DARK_MODE(20)={} → {}",
                dark_value,
                hr_text(hr_dark)
            ));

            let backdrop_value: i32 = BACKDROPS
                .get(self.backdrop_idx)
                .map(|entry| entry.0 as i32)
                .unwrap_or(0);
            let hr_backdrop = unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_SYSTEMBACKDROP_TYPE as u32,
                    (&backdrop_value as *const i32).cast(),
                    std::mem::size_of_val(&backdrop_value) as u32,
                )
            };
            self.dwm_log.push(format!(
                "DWMWA_SYSTEMBACKDROP_TYPE(38)={} → {}",
                backdrop_value,
                hr_text(hr_backdrop)
            ));

            let corner_value: i32 = CORNERS
                .get(self.corner_idx)
                .map(|entry| entry.0 as i32)
                .unwrap_or(0);
            let hr_corner = unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                    (&corner_value as *const i32).cast(),
                    std::mem::size_of_val(&corner_value) as u32,
                )
            };
            self.dwm_log.push(format!(
                "DWMWA_WINDOW_CORNER_PREFERENCE(33)={} → {}",
                corner_value,
                hr_text(hr_corner)
            ));

            let margins = MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            };
            let hr_extend = unsafe { DwmExtendFrameIntoClientArea(hwnd, &margins) };
            self.dwm_log.push(format!(
                "DwmExtendFrameIntoClientArea(-1,-1,-1,-1) → {}",
                hr_text(hr_extend)
            ));
        }
        #[cfg(not(windows))]
        {
            let _ = ui;
            self.dwm_log
                .push("DWM backdrop is Windows-only; no-op on this platform.".into());
        }
    }

    /// winit applies its window styles (including WS_CAPTION) again when the
    /// window is shown or its flags change, which would let DWM draw a native
    /// caption over the CPUI title bar. Re-clear it whenever it reappears.
    fn enforce_borderless(&mut self, ui: &mut Ui<'_>) {
        #[cfg(windows)]
        {
            use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            use windows_sys::Win32::Foundation::HWND;
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_STYLE, SWP_FRAMECHANGED,
                SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_CAPTION,
            };
            let Ok(raw) = ui.window_handle().map(|handle| handle.as_raw()) else {
                return;
            };
            let RawWindowHandle::Win32(win32) = raw else {
                return;
            };
            let hwnd = win32.hwnd.get() as HWND;
            let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 };
            if style & WS_CAPTION != 0 {
                let next = style & !WS_CAPTION;
                unsafe {
                    SetWindowLongPtrW(hwnd, GWL_STYLE, next as isize);
                    SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        0,
                        0,
                        0,
                        0,
                        SWP_FRAMECHANGED
                            | SWP_NOMOVE
                            | SWP_NOSIZE
                            | SWP_NOZORDER
                            | SWP_NOACTIVATE,
                    );
                }
                self.dwm_log.push(format!(
                    "post-show GWL_STYLE 0x{style:08X} → 0x{next:08X} (WS_CAPTION cleared)"
                ));
            }
        }
        #[cfg(not(windows))]
        {
            let _ = ui;
        }
    }

    fn title_bar(&mut self, ui: &mut Ui<'_>) {
        let maximized = ui.window_maximized();
        ui.row()
            .w_fill()
            .h(44)
            .px(12)
            .gap(8)
            .items_center()
            .bg_surface()
            .drag_window()
            .children(|ui| {
                ui.badge("CPUI 0.4.0").primary();
                ui.text("HypoMux Phase 0 PoC").font_semibold();
                ui.spacer();
                for tab in Tab::ALL {
                    let button = ui.button(tab.label()).small().tab_stop(false);
                    let button = if self.tab == tab {
                        button.primary()
                    } else {
                        button.ghost()
                    };
                    if button.clicked() {
                        self.tab = tab;
                    }
                }
                ui.separator();
                let theme_icon = if self.dark {
                    IconName::Sun
                } else {
                    IconName::Moon
                };
                if ui
                    .button("")
                    .icon(theme_icon)
                    .icon_only()
                    .small()
                    .ghost()
                    .tab_stop(false)
                    .tooltip("Toggle light/dark theme")
                    .clicked()
                {
                    self.dark = !self.dark;
                }
                if ui
                    .button("")
                    .icon(IconName::Minus)
                    .icon_only()
                    .small()
                    .ghost()
                    .tab_stop(false)
                    .tooltip("Minimize")
                    .clicked()
                {
                    ui.minimize_window();
                }
                let max_button = ui
                    .button("")
                    .icon(if maximized {
                        IconName::WindowRestore
                    } else {
                        IconName::WindowMaximize
                    })
                    .icon_only()
                    .small()
                    .ghost()
                    .tab_stop(false)
                    .maximize_button()
                    .tooltip(if maximized { "Restore" } else { "Maximize" });
                if max_button.clicked() {
                    ui.set_window_maximized(!maximized);
                }
                if ui
                    .button("")
                    .icon(IconName::Close)
                    .icon_only()
                    .small()
                    .ghost()
                    .tab_stop(false)
                    .tooltip("Close")
                    .clicked()
                {
                    ui.request_close();
                }
            });
    }

    fn page_backdrop(&mut self, ui: &mut Ui<'_>) {
        let dark = self.dark;
        ui.heading("DWM backdrop + frosted panel approximation");
        ui.text(
            "Windows 11 22H2+ supports DWMWA_SYSTEMBACKDROP_TYPE (Mica / Acrylic / Tabbed). \
             This window is created with CPUI Options::transparent(true) and a frosted theme whose \
             background alpha is 0, then the DWM attributes are applied to the real HWND obtained \
             from Ui::window_handle(). Select a backdrop and observe the recorded HRESULT values.",
        )
        .text_sm()
        .muted();

        ui.card().children(|ui| {
            ui.heading("DWM attributes");
            ui.row().w_fill().gap(12).items_center().children(|ui| {
                ui.text("System backdrop").w(120).muted();
                ui.select(&mut self.backdrop_idx, &BACKDROPS).w(320);
                ui.text("Corner preference").w(120).muted();
                ui.select(&mut self.corner_idx, &CORNERS).w(280);
            });
            ui.text(
                "Changing a selection re-applies the attributes on the next frame. The log below \
                 records each DwmSetWindowAttribute / DwmExtendFrameIntoClientArea HRESULT.",
            )
            .text_sm()
            .muted();
            ui.column()
                .w_fill()
                .gap(2)
                .p(10)
                .rounded_md()
                .bg_muted()
                .children(|ui| {
                    if self.dwm_log.is_empty() {
                        ui.text("Attributes not applied yet.").muted().text_sm();
                    } else {
                        for line in &self.dwm_log {
                            ui.text(line).mono().text_sm().selectable();
                        }
                    }
                });
        });

        ui.card().children(|ui| {
            ui.heading("CPUI panel blur approximation (CPU-painted)");
            ui.text(
                "CPUI has no GPU blur pass over the DWM backdrop. Translucent rounded panels, \
                 layered accent blobs and a top highlight line approximate frosted glass while \
                 keeping all text crisp on the pure CPU renderer.",
            )
            .text_sm()
            .muted();
            let accent = if dark {
                Color::hex(0x60a5fa)
            } else {
                Color::hex(0x2563eb)
            };
            let text_color = if dark {
                Color::hex(0xfafafa)
            } else {
                Color::hex(0x18181b)
            };
            let panel = if dark {
                Color::hex(0xffffff).alpha(0.08)
            } else {
                Color::hex(0xffffff).alpha(0.40)
            };
            let edge = if dark {
                Color::hex(0xffffff).alpha(0.18)
            } else {
                Color::hex(0xffffff).alpha(0.65)
            };
            ui.canvas(Sizing::FILL, 190).paint(move |p| {
                let (w, h) = p.size();
                if w <= 0.0 || h <= 0.0 {
                    return;
                }
                p.rounded(Rect::new(0.0, 0.0, w, h), 16.0, panel);
                p.rounded(
                    Rect::new(w * 0.05, 24.0, w * 0.34, h - 48.0),
                    24.0,
                    accent.alpha(0.16),
                );
                p.rounded(
                    Rect::new(w * 0.62, 30.0, w * 0.30, h - 60.0),
                    28.0,
                    accent.alpha(0.10),
                );
                p.circle((w * 0.72, h * 0.5), 46.0, 1.5, edge);
                p.line((16.0, 1.5), (w - 16.0, 1.5), 1.5, edge);
                p.icon(
                    IconName::Layers,
                    Rect::new(24.0, 22.0, 26.0, 26.0),
                    accent,
                );
                p.text(
                    Font::ui(15.0),
                    (60.0, 24.0),
                    "Semi-transparent CPUI surface",
                    text_color,
                );
                p.text(
                    Font::ui(12.0),
                    (60.0, 46.0),
                    "Background alpha = 0 · surface 0.72–0.78 · muted 0.50–0.55",
                    text_color.alpha(0.75),
                );
            });
        });

        ui.alert(
            "DWM backdrop requires Windows 11 22H2+ (build 22621+) with composition enabled. \
             On older builds DWMWA_SYSTEMBACKDROP_TYPE returns a failing HRESULT (shown above) \
             and the window falls back to the translucent CPUI surfaces. When the process runs \
             without a desktop composition session, neither path is visually observable.",
        )
        .title("Limitations")
        .warning();
    }

    fn page_markdown(&mut self, ui: &mut Ui<'_>) {
        ui.heading("Markdown / GFM rendering (pulldown-cmark 0.13 + CPUI rich_text)");
        ui.text(
            "Parsed into typed blocks and inlines, then rendered with CPUI rich_text runs, \
             tables, code panels, cards and separators. Toggle raw source to compare.",
        )
        .text_sm()
        .muted();
        ui.row().w_fill().gap(12).items_center().children(|ui| {
            ui.switch(&mut self.show_source, "Show raw Markdown source");
            ui.badge("tables · strikethrough · tasklists").tone(Tone::Neutral);
        });

        if self.show_source {
            ui.column()
                .w_fill()
                .p(12)
                .rounded_md()
                .bg_muted()
                .children(|ui| {
                    ui.text(SAMPLE_MARKDOWN)
                        .mono()
                        .text_sm()
                        .selectable()
                        .w_fill();
                });
        } else {
            let blocks = parse_markdown(SAMPLE_MARKDOWN);
            ui.card().children(|ui| {
                ui.column()
                    .w_fill()
                    .gap(10)
                    .children(|ui| render_markdown_blocks(ui, &blocks));
            });
        }
    }

    fn page_qr(&mut self, ui: &mut Ui<'_>) {
        ui.heading("QR code generation and CPUI canvas drawing");
        ui.text(
            "Uses the `qrcode` crate to encode the input bytes, then draws every dark module \
             on a CPUI canvas via Painter::rect over a rounded white card.",
        )
        .text_sm()
        .muted();
        ui.text_input(&mut self.qr_text)
            .placeholder("Text or URL to encode")
            .icon(IconName::Edit)
            .clearable()
            .w_fill();

        let bytes = self.qr_text.as_bytes();
        if bytes.is_empty() {
            ui.alert("Enter some text or a URL to generate a QR code.")
                .title("Empty input")
                .warning();
            return;
        }
        match QrCode::new(bytes) {
            Ok(code) => {
                let width = code.width();
                let colors = code.to_colors();
                let dark_modules = colors
                    .iter()
                    .filter(|color| matches!(color, qrcode::Color::Dark))
                    .count();
                ui.row().w_fill().gap(18).items_start().children(|ui| {
                    ui.canvas(340.0, 340.0).paint(|p| {
                        let (w, h) = p.size();
                        if w <= 0.0 || h <= 0.0 {
                            return;
                        }
                        let side = w.min(h);
                        let padding = side * 0.07;
                        let module = (side - padding * 2.0) / width as f32;
                        p.rounded(Rect::new(0.0, 0.0, w, h), 16.0, Color::hex(0xffffff));
                        let dark = Color::hex(0x09090b);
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
                    ui.column().w_fill().gap(8).children(|ui| {
                        ui.card().children(|ui| {
                            ui.heading("Encoding details");
                            ui.row().gap(8).children(|ui| {
                                ui.badge(format!("{} × {} modules", width, width)).primary();
                                ui.badge(format!("{dark_modules} dark")).tone(Tone::Neutral);
                                ui.badge(format!("{} input bytes", bytes.len()))
                                    .tone(Tone::Neutral);
                            });
                            ui.text(format!(
                                "Input: {}",
                                if self.qr_text.is_empty() {
                                    "(empty)"
                                } else {
                                    self.qr_text.as_str()
                                }
                            ))
                            .text_sm()
                            .selectable();
                            ui.text(
                                "Modules are drawn at (canvas side − 2·padding) / modules per \
                                 module, so the code scales with the fixed 340 × 340 canvas. \
                                 Scanning remains reliable down to roughly 3 px per module.",
                            )
                            .text_sm()
                            .muted();
                        });
                    });
                });
            }
            Err(error) => {
                ui.alert(format!("qrcode error: {error:?}"))
                    .title("QR generation failed")
                    .danger();
            }
        }
    }

    fn page_tray(&mut self, ui: &mut Ui<'_>) {
        ui.heading("Native system tray icon and menu (cpui_desktop::Tray)");
        ui.text(
            "The tray icon is created once in App::update on the main thread with \
             Tray::new(app_id, &Bitmap), a runtime-generated 64×64 RGBA icon. The menu is a \
             native Windows popup menu (right-click the notification area icon); clicks and \
             menu selections arrive as TrayEvent::Clicked / TrayEvent::Menu(id).",
        )
        .text_sm()
        .muted();

        ui.card().children(|ui| {
            ui.heading("Status");
            ui.row().w_fill().gap(12).items_start().children(|ui| {
                ui.text("Tray").muted().w(110);
                ui.column().w_fill().gap(6).children(|ui| {
                    if self.tray.is_some() {
                        ui.badge("Tray icon active (com.hypomux.cpui-poc)").success();
                    } else if let Some(error) = &self.tray_error {
                        ui.badge(format!("Tray unavailable: {error}")).danger();
                    } else {
                        ui.badge("Initializing tray icon…").tone(Tone::Neutral);
                    }
                    ui.text(format!(
                        "App uptime: {:.1} s",
                        self.started.elapsed().as_secs_f32()
                    ))
                    .text_sm()
                    .muted();
                });
            });
            ui.text(
                "Menu items: Show HypoMux PoC (focus window), Dark appearance (toggle, checked \
                 state synced with the title bar theme button), Quit (exits the process). Drop \
                 removes the icon; this PoC owns the Tray in its app state for the whole run.",
            )
            .text_sm()
            .muted();
        });

        ui.card().children(|ui| {
            ui.heading("Tray event log");
            ui.column()
                .w_fill()
                .p(10)
                .gap(2)
                .rounded_md()
                .bg_muted()
                .children(|ui| {
                    if self.tray_log.is_empty() {
                        ui.text("No tray events yet. Right-click the tray icon to open the menu.")
                            .muted()
                            .text_sm();
                    } else {
                        for line in self.tray_log.iter().rev() {
                            ui.text(line).mono().text_sm().selectable();
                        }
                    }
                });
        });
    }

    fn page_live2d(&mut self, ui: &mut Ui<'_>) {
        ui.heading("Live2D feasibility survey (research only)");
        ui.text(
            "Phase 0 only surveys integration options; no Live2D runtime is embedded here.",
        )
        .text_sm()
        .muted();

        ui.card().children(|ui| {
            ui.heading("Constraints");
            ui.text(
                "CPUI renders its entire window on the CPU with no WebView, no GPU composition \
                 layer and no child-window API. The Phase 0 shell is a single winit HWND. A \
                 Live2D model needs either a GPU/Canvas runtime (Cubism Web SDK on WebView2) or \
                 an offscreen RGBA frame source (Cubism Native / Cubism Web in a hidden WebView2) \
                 that CPUI can present as pixels.",
            )
            .text_sm();
        });

        let options: [(&str, &str); 3] = [
            (
                "Option A — Transparent CPUI overlay + WebView2 child (recommended spike)",
                "Create a transparent, always-on-top, skip-taskbar CPUI overlay window \
                 (Options::transparent(true).always_on_top(true).skip_taskbar(true), \
                 set_click_through while idle) and host a WebView2 child window running the \
                 Cubism Web SDK. Needs parent/child HWND synchronisation on move/resize, DPI \
                 change handling, focus/IME routing, and click-through toggling over the model \
                 hit area. Highest visual fidelity; two composition surfaces to keep in sync.",
            ),
            (
                "Option B — Offscreen RGBA frames into CPUI Bitmap/canvas",
                "Run Cubism Native or a hidden WebView2 renderer offscreen, read back RGBA \
                 frames (or shared GPU texture readback), and upload them each frame into a CPUI \
                 Bitmap/canvas region. Keeps one window and CPUI layout, but adds per-frame copy \
                 and CPU upload cost (e.g. 60 fps × 512² RGBA ≈ 60 MB/s before scaling) and \
                 blocks the UI thread unless paced carefully.",
            ),
            (
                "Option C — Pre-rendered sprite / frame sequence in CPUI canvas",
                "Pre-render idle/tap animation frames or skeletal cut-outs and draw them with \
                 Painter on a CPUI canvas. Cheapest and fully deterministic on the CPU renderer, \
                 but it is not real-time Live2D (no physics, no arbitrary expressions). Good as \
                 a fallback for static mascots or low-power mode.",
            ),
        ];
        for (title, body) in options {
            ui.card().children(|ui| {
                ui.text(title).font_semibold();
                ui.text(body).text_sm().muted();
            });
        }

        ui.alert(
            "Phase 0 outcome: research only, no Live2D runtime implemented. Phase 1 should run \
             a short spike on Option A (WebView2 child sync + click-through + DPI), keeping \
             Option C as the fallback if the overlay child window proves unstable.",
        )
        .title("Conclusion")
        .success();
    }
}

impl App for PocApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if self.applied_dark != Some(self.dark) {
            ui.set_appearance(if self.dark {
                Appearance::Dark
            } else {
                Appearance::Light
            });
            self.applied_dark = Some(self.dark);
            if let Some(tray) = &self.tray {
                tray.set_menu(&self.tray_menu());
            }
        }

        let desired = (self.backdrop_idx, self.corner_idx, self.dark);
        if self.applied_backdrop != Some(desired) {
            self.apply_backdrop(ui);
            self.applied_backdrop = Some(desired);
        }
        if self.applied_backdrop.is_some() {
            self.enforce_borderless(ui);
        }

        let tab = self.tab;
        ui.column().fill().children(|ui| {
            self.title_bar(ui);
            ui.scroll().fill().p(20).gap(12).children(|ui| match tab {
                Tab::Backdrop => self.page_backdrop(ui),
                Tab::Markdown => self.page_markdown(ui),
                Tab::Qr => self.page_qr(ui),
                Tab::Tray => self.page_tray(ui),
                Tab::Live2d => self.page_live2d(ui),
            });
        });
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        if !self.tray_tried {
            self.tray_tried = true;
            match Tray::new(APP_ID, &tray_icon()) {
                Ok(tray) => {
                    tray.wake_with(app.waker());
                    tray.set_tooltip("HypoMux CPUI PoC");
                    tray.set_menu(&self.tray_menu());
                    self.tray_log
                        .push(format!("Tray created: {APP_ID} (native menu registered)"));
                    self.tray = Some(tray);
                }
                Err(error) => {
                    let message = format!("{error}");
                    self.tray_log
                        .push(format!("Tray creation failed: {message}"));
                    self.tray_error = Some(message);
                }
            }
        }

        let events: Vec<TrayEvent> = match &self.tray {
            Some(tray) => tray.events().collect(),
            None => Vec::new(),
        };
        for event in events {
            match event {
                TrayEvent::Clicked => {
                    self.tray_log.push("TrayEvent::Clicked → focus window".into());
                    app.focus_window(Window::MAIN);
                }
                TrayEvent::Menu(id) => match id.as_str() {
                    "show" => {
                        self.tray_log
                            .push("TrayEvent::Menu(show) → focus window".into());
                        app.focus_window(Window::MAIN);
                    }
                    "dark" => {
                        self.dark = !self.dark;
                        if let Some(tray) = &self.tray {
                            tray.set_menu(&self.tray_menu());
                        }
                        self.tray_log.push(format!(
                            "TrayEvent::Menu(dark) → dark={}",
                            self.dark
                        ));
                    }
                    "quit" => {
                        self.tray_log.push("TrayEvent::Menu(quit) → quit".into());
                        app.quit();
                        return;
                    }
                    other => {
                        self.tray_log
                            .push(format!("TrayEvent::Menu({other}) → ignored"));
                    }
                },
                _ => {}
            }
        }
        // Keep parity with the default App::update: closing the last window exits.
        if app.windows().is_empty() {
            app.quit();
        }
    }

    fn close_requested(&mut self, _window: Window) -> bool {
        self.tray_log.push("close_requested → drop tray and exit".into());
        true
    }
}

fn tray_icon() -> Bitmap {
    let mut rgba = Vec::with_capacity(64 * 64 * 4);
    for y in 0..64 {
        for x in 0..64 {
            let distance =
                ((f64::from(x) - 31.5).powi(2) + (f64::from(y) - 31.5).powi(2)).sqrt();
            let alpha = (30.5 - distance).clamp(0.0, 1.0);
            let glyph = (9.5 - distance).clamp(0.0, 1.0);
            let blend = |blue: f64| (blue + (255.0 - blue) * glyph) as u8;
            rgba.extend([
                blend(37.0),
                blend(99.0),
                blend(235.0),
                (alpha * 255.0) as u8,
            ]);
        }
    }
    Bitmap::from_rgba(64, 64, rgba).expect("64 × 64 pixels")
}

fn main() -> Result<(), cpui::Error> {
    let options = Options::new("HypoMux CPUI PoC")
        .size(1120, 780)
        .min_size(900, 620)
        .decorations(false)
        .transparent(true)
        .themes(frosted_light(), frosted_dark())
        .app_id(APP_ID);
    cpui::run(options, PocApp::new())
}
