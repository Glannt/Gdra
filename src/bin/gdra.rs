//! The v0.5 program: the worker modes, or the resident with its windows. It replaces `image-converter` when it is
//! complete (step 11).
#![windows_subsystem = "windows"] // debug builds too: a worker must never flash a console

use image_converter::{resident, security::sandbox, worker};

fn main() {
    let mut args = std::env::args_os().skip(1).peekable();
    let code = match args.peek().and_then(|a| a.to_str()) {
        #[cfg(debug_assertions)]
        Some(image_converter::ui::shot::ARG) => image_converter::ui::shot::main(args.skip(1)),
        Some(worker::ARG) => worker::main(),
        Some(sandbox::WORKER_ARG) => sandbox::worker_main(&args.nth(1).map(std::path::PathBuf::from).unwrap_or_default()),
        Some(resident::REMOVE_MENU) => resident::remove_menu(),
        _ => resident::main(args),
    };
    std::process::exit(code);
}
