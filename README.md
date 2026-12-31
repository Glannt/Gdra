# Gdra

Gdra is an offline Windows desktop tool for working with files. Everything runs on your PC; nothing is uploaded. The only network use is the optional FFmpeg download for audio.

- Convert and compress images. Formats: JPG, PNG, WebP, AVIF, BMP, TIFF, GIF, ICO, TGA, QOI, SVG input. Presets and size estimates.
- Image threat scanner: checks images for hidden payloads, scripts in SVG, and malformed headers. It can also call Microsoft Defender or ClamAV if they are installed.
- Audio conversion to MP3 and WAV, and a media stream inspector in File info (uses FFmpeg, see [Audio and FFmpeg](#audio-and-ffmpeg)).
- Wheel: drag files in Explorer, tap Shift and drop them on an action, or select files and press Ctrl+Alt+Space. It converts, compresses, rotates, edits, zips, extracts, copies, moves and shows file info.
- Explorer menu: the common actions when you right-click a file, see [Explorer menu](#explorer-menu).
- Clipboard to file: Ctrl+Alt+V saves the copied image or text in the Explorer folder in front.
- Activity: every job with its results, undo, and retry for failed files.

Originals are never changed; results are new files. Gdra waits in the tray. Each feature has its own page with a switch.

## Download

Each [release](https://github.com/Glannt/Gdra/releases) has two downloads. Both need Windows 10/11 x64.

- `Gdra-vX.Y.Z-windows-x64-setup.exe`: the installer. It lets you pick per-user or all-users install, the folder, the Start menu folder, a desktop shortcut and start with Windows. It adds an entry to Settings › Apps for uninstalling.
- `Gdra-vX.Y.Z-windows-x64.exe`: the portable build. Run it from any folder; nothing is installed.

Each release lists the SHA-256 of each file. Check it with:

```powershell
Get-FileHash .\Gdra-vX.Y.Z-windows-x64.exe -Algorithm SHA256
```

See the [Code signing policy](#code-signing-policy) for how release builds are made and signed.

## Explorer menu

Turn it on with the switch on the "Explorer menu" page. It needs no administrator rights. Then right-click a file and choose "Gdra". On Windows 11 it is under "Show more options" (Shift+F10).

- Images: convert to PNG, JPG, WebP or AVIF, compress, edit. Audio: convert to MP3 or WAV. ZIP: extract. Other files and folders: compress to ZIP.
- "All actions…" opens the wheel for the selected files.
- Windows hides the menu when more than 100 files are selected. Use the wheel shortcut then.
- If you move the portable exe, start it once from the new place. The menu then points to it.

## Uninstall

Installer: uninstall Gdra from Settings › Apps › Installed apps. It removes the Explorer menu and asks whether to delete your settings too.

Portable:

1. Turn off the "Explorer menu" page, if you turned it on. This removes the menu from Windows.
2. Turn off "Start with Windows" on the General page, if you turned it on.
3. Choose Exit in the menu of the tray icon.
4. Delete the exe.
5. Delete the folder `%APPDATA%\Gdra`. It holds settings, history and the quarantine.
6. Delete the folder `%LOCALAPPDATA%\Gdra\ffmpeg`, if you downloaded FFmpeg (or remove it first on the Audio page).

If the exe is gone but the menu is still there: start any copy of Gdra, turn the menu on and off again.

## Build from source

```powershell
cargo test
cargo build --release
```

Needs current stable Rust (edition 2024) with the MSVC toolchain. The release steps are in [docs/RELEASE-CHECKLIST.md](docs/RELEASE-CHECKLIST.md).

## Audio and FFmpeg

Gdra converts audio files to MP3 or WAV from the wheel and the Explorer menu, and shows the container and streams of audio and video files in File info. This uses FFmpeg. Gdra itself does not bundle FFmpeg.

- The first time you use an audio action, Gdra offers to download FFmpeg 9.1 (LGPL-3.0-or-later, about 83 MB) from [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds). The download is checked by SHA-256 and unpacked to `%LOCALAPPDATA%\Gdra\ffmpeg`.
- If ffmpeg is already on `PATH`, Gdra uses it and offers no download. A copy downloaded earlier by Gdra takes precedence over `PATH`.
- Remove the download on the Audio page. That page also opens FFmpeg's licence text. FFmpeg's source is at the link above.

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- Release executables are built only by the [release workflow](.github/workflows/release.yml) on GitHub-hosted runners, from the tagged source in this repository.
- From v0.5.0 the tag of a release is signed with the [release key](.github/allowed_signers); the workflow refuses any other tag.
- Every signing request is approved by hand.
- Only Gdra's own binaries are signed.

Team roles:
- Committers and reviewers: [Glannt](https://github.com/Glannt)
- Approvers: [Glannt](https://github.com/Glannt)

## Privacy policy

Gdra connects to the network only when you accept the FFmpeg download described in [Audio and FFmpeg](#audio-and-ffmpeg). It sends no personal data.

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

Gdra has no telemetry and no update check. Settings and history are stored only in `%APPDATA%\Gdra`. The optional FFmpeg download is stored in `%LOCALAPPDATA%\Gdra\ffmpeg`.

## License

[MIT](LICENSE). Third-party notices: [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt), also shown under General › About.
