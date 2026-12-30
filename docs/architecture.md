# Architecture

One exe, `Gdra.exe`, in several short or long lives:

```text
Gdra.exe                      resident: tray, hooks, all windows, job queue, settings, history, Explorer menu server
  └── Gdra.exe --worker       one task, then exit: a job, preview, scan, file info, file dialog, clipboard, FFmpeg, undo
        ├── Gdra.exe --scan-worker <file>   test-decodes one image with a 2 GB memory cap
        └── ffmpeg, ffprobe, curl, Microsoft Defender or ClamAV
```

The resident never decodes an image. What needs much memory or may crash runs in a worker, so the memory goes back to Windows when the worker ends.

## Layers

`ui`, `win` → `app` → `ipc`, `domain`. `worker` → `engine`, `media`, `files`, `security` → `domain`. An arrow means "may use".

| Folder | What is in it |
|---|---|
| `domain` | Operations and modules (tables), settings, presets, failure reasons, Explorer menu keys, safe output, undo. No windows. |
| `ipc` | Messages between the resident and a worker, with their limits. The resident trusts nothing it reads. |
| `app` | State of the resident: settings file, jobs, history, list of the Images page, scan, FFmpeg. No window code. |
| `ui` | The window toolkit (tiny-skia for shapes, DirectWrite for text), pages, wheel, notices and dialogs. |
| `win` | Tray, hooks, shell, registry, monitors, the COM object of the Explorer menu. |
| `worker` | The tasks of `--worker`. |
| `engine` | Decode, edit and encode images. `pipeline` is the only way from image file to image file. |
| `media` | FFmpeg: find, download, run, probe. File information. |
| `files` | Copy, move, clipboard to file, zip. |
| `security` | Image scan, sandbox, quarantine. |
| `resident.rs`, `shortcuts.rs` | The message loop, and what happens after a shortcut, a drop or a menu choice. |

To add a module: a row in `domain/modules.rs`, its operations in `domain/registry.rs`, their work in `worker/batch.rs`, and a page in `ui/main_window.rs`.

## Threads

- **Main:** owns every window and all state, and sleeps until a message comes. No timer runs while nothing moves.
- **Input:** the mouse and keyboard hooks. It exists only while the wheel or a shortcut is on. The hooks compare numbers and post a message.
- **One per worker:** reads its answers and posts them to the main thread.
- A question to Explorer runs on a thread of its own. After 2 seconds the answer counts as "nothing selected".
- In a worker, files share half of the logical cores. A file starts only when its estimated memory fits.

## Rules that must hold

- No input of a job is ever replaced. A result is written to a temp file, checked, then given a free name. "Replace earlier results" sends the old result to the Recycle Bin.
- Images are scanned before they are decoded. A dangerous one is not decoded.
- One job at a time. Cancel asks the worker first, then ends it with everything it started, and deletes its temp files.
- A file that crashes a worker fails alone: the files that were open run again one by one in a new worker.
- Results hold pixels only; EXIF and ICC data are not copied. Resizing keeps the aspect ratio.
- `jobs.tsv`, operation ids and the names of settings do not change between versions.

## Files

- `%APPDATA%\Gdra\data`: `settings.txt`, `jobs.tsv`, `quarantine`, `blocklist.txt`. `app.ron` from 0.4 is read once and never changed.
- `%LOCALAPPDATA%\Gdra\ffmpeg`: FFmpeg, when the user downloaded it.
- Registry, only while switched on: the `Run` entry, and the keys of the Explorer menu under `HKCU\Software\Classes`.

## Looking at the windows without opening one

Debug builds draw a page into a picture: `gdra --shot images out.png --theme dark --lang vi --scale 1.5`. `--isolated --data <folder>` runs Gdra beside an installed one, without its tray icon, hooks, registry or data.
