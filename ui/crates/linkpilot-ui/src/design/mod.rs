//! Apple/macOS HIG design tokens and reusable CPUI components.
//!
//! All shell chrome and page surfaces derive their colors, radii, type and
//! spacing from the active CPUI `Theme`. Grouped surfaces stay single-layered
//! with a quiet hairline, a subtle theme-derived vertical gradient, one soft
//! static ambient shadow and a 12-16 px card radius. In-group feedback is a
//! flat notice row, empty states use a plain icon, and toolbar danger/disabled
//! actions stay restrained until the final confirmation dialog.

mod components;
mod layout;
mod theme;
mod tokens;

pub(crate) use components::*;
pub(crate) use layout::*;
pub(crate) use theme::*;
pub(crate) use tokens::*;

#[cfg(test)]
mod tests;
