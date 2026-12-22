//! Product Markdown / GFM rendering for Release Notes and documentation cards.
//!
//! Adapted from the Phase 0 `linkpilot-poc` Markdown lab: `pulldown-cmark` parses
//! headings, paragraphs, emphasis, strikethrough, links, images, task lists,
//! fenced code, block quotes, lists, GFM tables and rules into a small block
//! model drawn with CPUI `rich_text`, `table` and containers.

mod parser;
mod qr;
mod render;

#[allow(unused_imports)]
pub use parser::*;
pub use qr::*;
pub use render::*;

#[cfg(test)]
mod tests;
