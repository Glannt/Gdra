// Release builds are GUI apps: no console window. Debug builds keep one for eprintln! output.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod egui_app;
mod platform;
mod state;
#[path = "egui_ui/mod.rs"] // the v0.4 UI, deleted whole in step 11 of v0.5; the new toolkit is `image_converter::ui`
mod ui;
// The library holds the core; the app uses it instead of compiling the same modules a second time.
use image_converter::{domain, engine, files, media, security, utils};

fn main() -> eframe::Result {
    // `--scan-worker <file>`: test-decode one file in this throwaway process (see security::sandbox).
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|a| a == security::sandbox::WORKER_ARG) {
        let file = args.next().map(std::path::PathBuf::from).unwrap_or_default();
        std::process::exit(security::sandbox::worker_main(&file));
    }
    // SPEC FR-GEN-002: one resident instance; a second launch just exits (the first one is in the tray).
    // Isolated runs (debug demos, `--isolated` for measuring) sit beside a real instance: no hooks, no saving.
    let demo = platform::isolated();
    if !demo && !platform::first_instance() { return Ok(()); }
    // A debug exe in the Run list gets a console at sign-in; closing it would kill the resident app.
    #[cfg(all(windows, debug_assertions))]
    if std::env::args().any(|a| a == "--minimized") { unsafe { windows_sys::Win32::System::Console::FreeConsole(); } }
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Gdra")
            .with_inner_size([1120.0, 700.0])
            .with_min_inner_size([860.0, 540.0])
            .with_icon(std::sync::Arc::new(eframe::egui::IconData { rgba: ui::icons::app_icon_rgba(64).unwrap_or_default(), width: 64, height: 64 }))
            .with_decorations(false) // Gdra draws its own title bar (components/title_bar.rs)
            .with_transparent(true), // lets the Acrylic backdrop show through (Settings › Appearance)
        persist_window: !demo,
        ..Default::default()
    };
    eframe::run_native(
        "Gdra", // stable app id: window state lives in %APPDATA%/Gdra
        options,
        Box::new(|cc| Ok(Box::new(egui_app::ImageConverterApp::new(cc)))),
    )
}

