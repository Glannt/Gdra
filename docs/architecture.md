# Architecture and phase map

```text
UI (eframe/egui)
  └── AppState
       ├── domain: formats, presets, operations (registry), modules, settings, failure reasons; no UI
       ├── app: settings.txt, import of the v0.4.0 app.ron, job history (not used by the egui UI yet)
       └── engine
            ├── decoder: ImageReader -> DynamicImage
            ├── pipeline: scan -> decode -> edit/resize -> encoder -> check -> temp file -> publish
            ├── encoder: libwebp wrapper / image AVIF encoder
            └── worker: bounded Rayon pool + mpsc progress events
```

## Completed implementation scope

| Phase | Included behavior |
|---|---|
| 02 | JPG/JPEG/PNG detection, fast header dimension read, full decode, decode error propagation |
| 03 | WebP lossy quality encoder via `webp` crate (`img` feature) |
| 04 | AVIF encoder via `image::codecs::avif::AvifEncoder` |
| 05 | Multi-file queue, recursive directory scan, duplicate input filtering, output path, inputs are never replaced |
| 06 | Rayon thread pool capped at 8 workers, background execution, progress events, cooperative cancellation |
| 07 | Settings panel, dimensions, cached thumbnail preview, per-file state, progress bar, output sizes and errors |

## Threading model

- The egui thread owns `AppState` and polls a standard MPSC receiver.
- A background coordinator owns a dedicated Rayon pool.
- Each Rayon task decodes, optionally resizes, and encodes one image.
- AVIF's internal Rayon usage is limited to one thread per encode to reduce nested oversubscription; batch-level parallelism is controlled by the worker pool.
- Cancellation is cooperative. An encode already in progress is allowed to finish; tasks that have not started are marked skipped.

## Important behavior

- Import reads image dimensions from the header rather than decoding the full image on the UI thread.
- Actual decoding happens in background conversion workers.
- Output defaults to a `converted` folder beside each input file. A selected output folder receives all results directly.
- The current implementation does not preserve EXIF/ICC metadata. Decoding and re-encoding writes pixel data only.
- Resize values are maximum dimensions and preserve aspect ratio.
- Files with the same name in a shared output folder get " (2)", " (3)" and so on.
