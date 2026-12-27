//! The windows of v0.5 and their toolkit: tiny-skia for shapes, DirectWrite for text, one immediate pass per message.
//! Only `window` and what it uses (`edit_box`, `access`) know Win32 windows; views and widgets get events and a canvas.
mod access;
pub mod canvas;
pub mod core;
mod edit_box;
#[cfg(debug_assertions)]
pub mod gallery;
pub mod i18n;
pub mod main_window;
mod pages;
#[cfg(debug_assertions)]
pub mod shot;
pub mod text;
pub mod theme;
pub mod widgets;
pub mod window;
