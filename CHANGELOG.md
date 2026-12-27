# Changelog

Gdra uses semantic versioning while it is 0.x:
- A patch release (0.0.1) has a few fixes or small features.
- A minor release (0.1.0) has a large feature or a new or reworked module.

## Unreleased

### Fixed
- An image could be overwritten by its own result: with "Overwrite existing files" on, the output folder set to the image's folder and the format kept. No input of a job is ever replaced now, whatever the settings and however its path is written.
- Two dangerous files with the same content, quarantined in the same second, got the same name and one was lost. Every file now has its own name, and restore never replaces a file.
- Two images that differ only in extension (`a.png`, `a.jpg`), or in the part after a dot (`b.v1.png`, `b.v2.png`), no longer end up in one output file.
- SVG to PNG could save the SVG text under a `.png` name when it was smaller.
- Convert to TGA from the wheel failed with "Output failed validation".
- An image that is too large for the 2 GB scan sandbox was called dangerous and quarantined. It is now "Could not be scanned" and stays where it is.
- Move to another drive: if Gdra or the PC stopped on the way, half a file could be left under the final name. A file that is locked is now left in place instead of ending up in both folders.
- Copy to, with a destination inside the copied folder, copied the copy into itself without end.
- Zip read every file into memory at once and failed on files over 4 GB.
- Cancelling an audio conversion could leave a `.gdra-*.tmp` file behind when ffmpeg on `PATH` is a Chocolatey or Scoop shim.

### Changed
- "Overwrite existing files" is now "Replace earlier results": the old result goes to the Recycle Bin. Where there is none (USB stick, network drive), the new one gets " (2)".
- An existing output is no longer an error: the new file gets " (2)".
- Compress and Convert check every image before decoding, also with scan on add off. A dangerous file is reported as "Blocked".
- The preview decodes the original once and writes no temp files; the target size needs about a third fewer encodes.

## v0.4.0

### Added
- Audio conversion to MP3 and WAV from the wheel (`convert.audio.mp3`, `convert.audio.wav`). Output keeps the file name with the new extension and never replaces a file (` (2)` is added only on a name collision); cancel stops FFmpeg and removes the temp file.
- FFmpeg on first use: Gdra offers to download a pinned LGPL FFmpeg 9.1 build (about 83 MB, checked by SHA-256) into `%LOCALAPPDATA%\Gdra\ffmpeg`. If ffmpeg is already on `PATH`, Gdra uses it and offers no download. A copy downloaded earlier by Gdra takes precedence over `PATH`.
- Settings › Advanced › Media: FFmpeg status, remove download, FFmpeg licence text and source link.
- Media stream inspector in File info: container and streams of audio and video files.
- M4A/M4B files with a generic brand (`mp42`, `isom`) are recognised as audio.

### Changed
- README: "Audio and FFmpeg" section; privacy text now mentions the optional download.
- CI installs ffmpeg so the audio integration tests run.

### Known limitations
- Only MP3 and WAV output in 0.4.0. Other formats come in later 0.4.x releases.
- FFmpeg downloads come from a pinned BtbN autobuild URL that may disappear. If it does, install ffmpeg on `PATH`.
- The converted output uses the first audio stream of the file.
- FFmpeg is not code-signed by Gdra.

## v0.3.5

### Added
- Installer (`Gdra-vX.Y.Z-windows-x64-setup.exe`) next to the portable exe. It is a setup wizard with pages for install mode (just me or all users), welcome, licence, folder, Start menu folder, options (desktop shortcut, start with Windows), ready and finish. It adds an uninstall entry. The uninstaller removes the startup entry and offers to delete settings.

## v0.3.4

### Fixed
- A debug build started with Windows no longer leaves a console window open; closing that window no longer quits Gdra.

## v0.3.3

### Changed
- New app icon: the Gdra drop-and-splash mark on a white tile, for the exe, window, taskbar and tray.
- Releases are built and published by GitHub Actions from the tagged source. Ready for SignPath code signing.
- README rewritten: download, uninstall, code signing policy, privacy policy.

## v0.3.2

### Fixed
- No console window opens behind Gdra when it starts.

### Added
- Application manifest: runs as the current user (never asks for administrator rights), Windows 10/11, sharp on high-DPI screens, long paths.

### Known limitations
- The exe is not code-signed yet. On first run Windows SmartScreen may say "Windows protected your PC": choose More info, then Run anyway. Microsoft Defender finds no threat in it.

## v0.3.1

### Changed
- Releases ship `Gdra.exe` itself, not a zip. Download and run it.

### Added
- Explorer › Properties › Details shows the product name, version and copyright.
- Settings › Advanced › "Third-party licences" opens the notices of the open-source parts. They are built into the exe.

## v0.3.0 (first public release)

### Added
- File kinds are detected from the file contents, not the name. For example, a PDF renamed `.jpg` is treated as a PDF, so image operations are not offered for it.
- Jobs show Waiting → Checking files → Running.
  - Jobs run one at a time.
  - A file that was deleted or replaced after you picked it is reported and left untouched.
- Jobs page: "Retry failed" runs only the items that failed.
- Gdra gives unused memory back to Windows after start-up, when hidden or minimized, and after work. Typical use is under 30 MB.

### Security
- `zip` updated to 9.x. This clears RUSTSEC-2026-0367/0368/0369/0429/0545/0548. Gdra's own extraction never used the affected `extract` functions: it refuses unsafe paths, skips links, and caps size and entry count.
- Snap Layouts window procedure is installed in a race-free order.

### Known limitations
- The executable is not code-signed. Windows SmartScreen may warn on first run.
- Windows only (x64).
- Multi-page TIFF: only the first page is converted.
- Global keys are not seen while an elevated (administrator) app is in front.

## v0.2.6
- Image test corpus: transparency, broken files, size bombs, bad ICC profiles, animated GIF, 16-bit input.
- Fixed: 16-bit and grayscale images failed to convert to WebP.

## v0.2.5
- SVG input, drawn with resvg. No external files are read.
- The scanner checks SVG for scripts, event handlers and entities.

## v0.2.4
- Compression presets: Web, Email, Archive, and your own.
- Estimated output size is shown before compressing.

## v0.2.3
- EXIF orientation is applied, so phone photos come out upright.
- The decoder is chosen from file contents.
- JPG output puts transparent areas on white.

## v0.2.2
- Reorder wheel items by drag.
- Editor preview.
- Windows 11 Snap Layouts on the maximize button.

## v0.2.1
- App and .exe icon.
- Seasonal look follows the local month and region.
- Notifications switch.

## v0.2.0
- Low-level keyboard hook with recorded keys.
- Acrylic backdrop.
- Own title bar.
- Seasonal wheel.

## v0.1.0 – v0.1.5
- Offline image converter and compressor with an image threat scanner.
- Resident radial wheel, file actions, global shortcuts, clipboard to file, image editor.
