//! Appearance visual model, CPUI theme derivation and CPU wallpaper pipeline.
//!
//! Pure functions here are unit-tested without a window or backend: parsing
//! Wails-compatible appearance JSON, accent/material/opacity mapping, cover /
//! contain / fill scaling, brightness/contrast/saturation, overlay tint, CPU
//! box blur and opaque compositing. The shell caches the resulting `Bitmap`
//! keyed by appearance revision + window size + blur parameters so the CPU
//! work happens once per save or resize, never per frame.

mod image;
mod model;
mod theme;
mod wallpaper;

pub use image::*;
pub use model::*;
pub use theme::*;
pub use wallpaper::*;

#[cfg(test)]
mod tests;
