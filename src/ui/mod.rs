//! The window toolkit of v0.5: tiny-skia for shapes, DirectWrite for text, one immediate pass per message. Nothing here
//! opens a window; a window hands in its events and a canvas.
pub mod canvas;
pub mod core;
#[cfg(debug_assertions)]
mod gallery;
pub mod i18n;
#[cfg(debug_assertions)]
pub mod shot;
pub mod text;
pub mod theme;
pub mod widgets;
