//! CPUI rendering of parsed Markdown blocks.

use cpui::{RichTextUi, TableColumn, Ui};

use super::parser::{parse_markdown, plain_text, MdBlock, MdInline};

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
                            ui.text(lang).text_sm().mono().muted().selectable();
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
                            ui.text(marker).muted().w(26).selectable();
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
