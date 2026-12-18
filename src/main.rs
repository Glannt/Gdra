mod app;
mod platform;
mod state;
mod ui;
// The library holds the core; the app uses it instead of compiling the same modules a second time.
use image_converter::{domain, engine, models, security, utils};

fn main() -> eframe::Result {
    // `--scan-worker <file>`: test-decode one file in this throwaway process (see security::sandbox).
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|a| a == security::sandbox::WORKER_ARG) {
        let file = args.next().map(std::path::PathBuf::from).unwrap_or_default();
        std::process::exit(security::sandbox::worker_main(&file));
    }
    // SPEC FR-GEN-002: one resident instance; a second launch just exits (the first one is in the tray).
    // Debug demo runs (GDRA_DEMO_*) sit beside a real instance and install no hooks.
    let demo = cfg!(debug_assertions) && std::env::var_os("GDRA_DEMO_WHEEL").is_some();
    if !demo && !platform::first_instance() { return Ok(()); }
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("Gdra")
            .with_inner_size([1120.0, 700.0])
            .with_min_inner_size([860.0, 540.0])
            .with_icon(std::sync::Arc::new(eframe::egui::IconData { rgba: ui::icons::app_icon_rgba(64).unwrap_or_default(), width: 64, height: 64 }))
            .with_decorations(false) // Gdra draws its own title bar (components/title_bar.rs)
            .with_transparent(true), // lets the Acrylic backdrop show through (Settings › Appearance)
        persist_window: true,
        ..Default::default()
    };
    eframe::run_native(
        "Gdra", // stable app id: window state lives in %APPDATA%/Gdra
        options,
        Box::new(|cc| Ok(Box::new(app::ImageConverterApp::new(cc)))),
    )
}
