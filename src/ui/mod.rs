//! The windows of v0.5 and their toolkit: tiny-skia for shapes, DirectWrite for text, one immediate pass per message.
//! Only `window` and what it uses (`edit_box`, `access`) know Win32 windows; views and widgets get events and a canvas.
mod access;
pub mod canvas;
pub mod core;
pub mod dialog;
mod edit_box;
pub mod editor;
pub mod ffmpeg;
#[cfg(debug_assertions)]
pub mod gallery;
pub mod guide;
pub mod i18n;
pub mod info;
pub mod main_window;
pub mod notice;
mod pages;
mod place;
pub mod season;
#[cfg(debug_assertions)]
pub mod shot;
pub mod text;
pub mod theme;
pub mod wheel;
pub mod wheel_paint;
pub mod wheel_window;
pub mod widgets;
pub mod window;
