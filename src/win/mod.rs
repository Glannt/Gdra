//! What Gdra asks of Windows outside its own windows: tray icon, native menus, input hooks, dropped files, shell,
//! registry, monitors, other processes.
pub mod drop;
pub mod hooks;
pub mod keys;
pub mod menu;
pub mod process;
pub mod shell;
pub mod system;
pub mod tray;
pub mod verb;

use windows::Win32::UI::WindowsAndMessaging::WM_APP;

/// Messages to the hidden window of the resident. `app` or a worker thread has something to do.
pub const WM_WORK: u32 = WM_APP + 1;
/// Another Gdra was started: show the main window.
pub const WM_SHOW: u32 = WM_APP + 2;
/// From the tray icon.
pub const WM_TRAY: u32 = WM_APP + 3;
/// A `hooks::Signal`.
pub const WM_INPUT: u32 = WM_APP + 4;

fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
