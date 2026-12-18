# PixelForge — Image Converter (Phase 02–07)

Offline Windows desktop app to batch convert JPG/JPEG/PNG into WebP or AVIF.

## Included
- Phase 02: JPG/JPEG/PNG decoder, validation, dimensions and file metadata.
- Phase 03: lossy WebP encoding using `webp` (libwebp wrapper).
- Phase 04: AVIF encoding using `image`'s `AvifEncoder`.
- Phase 05: batch queue, recursive folder scan, duplicate input filtering, output folder and overwrite guard.
- Phase 06: bounded Rayon worker pool, progress events and cancellation request.
- Phase 07: conversion progress, status table, file details, settings, optional resize, summary and errors.

## Requirements
- Current stable Rust toolchain (edition 2024).
- On Windows, install the Rust MSVC toolchain and Visual Studio Build Tools if your environment requests a linker.

## Run
```powershell
rustup update stable
cargo fetch
cargo check
cargo test
cargo run
```

Release build:
```powershell
cargo build --release
```

## Output behavior
- If no output folder is selected, files are written into a `converted` folder beside each input file.
- If an output folder is selected, all converted files are written directly into it.
- Existing output files are skipped with an error status unless `Overwrite existing files` is enabled.
- Current pipeline decodes and re-encodes pixels; EXIF/ICC metadata is not preserved. Treat this as metadata stripping, not metadata-copy support.
- Resize fields are maximum dimensions; aspect ratio is preserved.
- AVIF speed is 1 (slowest) to 10 (fastest). Quality is 1–100.

## Notes / limitations
- Cancellation is cooperative: tasks not yet started are skipped; in-flight encoding finishes before the worker exits.
- Progress is reported per image, not per encoder stage.
- The UI renders a cached thumbnail preview for the selected input image, or the converted output after successful completion.
- Recursive scan is enabled by default. Only JPG/JPEG/PNG are accepted.
- Output filename collisions from different source folders can occur when a single output directory is used; keep distinct names or separate output folders.

## Checks
The source bundle was generated and statically reviewed, but this execution environment has no Rust toolchain. Run `cargo check` and `cargo test` on the target Windows machine before relying on the binary.
