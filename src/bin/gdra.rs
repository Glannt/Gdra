//! The v0.5 program. So far it only has the worker modes and `--shot`; without one of them it does nothing. It replaces
//! `image-converter` when the new windows are complete.
#![windows_subsystem = "windows"] // debug builds too: a worker must never flash a console

use image_converter::{security::sandbox, worker};

fn main() {
    let mut args = std::env::args_os().skip(1);
    let code = match args.next() {
        #[cfg(debug_assertions)]
        Some(a) if a == image_converter::ui::shot::ARG => image_converter::ui::shot::main(args),
        Some(a) if a == worker::ARG => worker::main(),
        Some(a) if a == sandbox::WORKER_ARG => sandbox::worker_main(&args.next().map(std::path::PathBuf::from).unwrap_or_default()),
        _ => 0,
    };
    std::process::exit(code);
}
