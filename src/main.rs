mod app;
mod engine;
mod models;
mod security;
mod state;
mod ui;
mod utils;

fn main() -> eframe::Result {
    // `--scan-worker <file>`: test-decode one file in this throwaway process (see security::sandbox).
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|a| a == security::sandbox::WORKER_ARG) {
        let file = args.next().map(std::path::PathBuf::from).unwrap_or_default();
        std::process::exit(security::sandbox::worker_main(&file));
    }
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("PixelForge — Image Converter")
            .with_inner_size([1320.0, 760.0])
            .with_min_inner_size([1000.0, 600.0]),
        persist_window: true,
        ..Default::default()
    };
    eframe::run_native(
        "PixelForge", // stable app id: window state lives in %APPDATA%/PixelForge
        options,
        Box::new(|cc| Ok(Box::new(app::ImageConverterApp::new(cc)))),
    )
}
