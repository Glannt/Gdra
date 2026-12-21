# Gdra

Gdra is an offline Windows desktop tool for working with files. Everything runs on your PC; nothing is uploaded. The only network use is the optional FFmpeg download for audio.

- Convert and compress images. Formats: JPG, PNG, WebP, AVIF, BMP, TIFF, GIF, ICO, TGA, QOI, SVG input. Presets and size estimates.
- Image threat scanner: checks images for hidden payloads, scripts in SVG, and malformed headers. It can also call Microsoft Defender or ClamAV if they are installed.
- Audio conversion to MP3 and WAV from the wheel, and a media stream inspector in File info (uses FFmpeg, see [Audio and FFmpeg](#audio-and-ffmpeg)).
- Radial wheel and global shortcuts for file actions: zip/extract, copy or move to, copy name/path, file info, clipboard to file, image editor.
- Jobs page: one job at a time, retry failed items.

## Download

Each [release](https://github.com/Glannt/Gdra/releases) has two downloads. Both need Windows 10/11 x64.

- `Gdra-vX.Y.Z-windows-x64-setup.exe`: the installer. It lets you pick per-user or all-users install, the folder, the Start menu folder, a desktop shortcut and start with Windows. It adds an entry to Settings › Apps for uninstalling.
- `Gdra-vX.Y.Z-windows-x64.exe`: the portable build. Run it from any folder; nothing is installed.

Each release lists the SHA-256 of each file. Check it with:

```powershell
Get-FileHash .\Gdra-vX.Y.Z-windows-x64.exe -Algorithm SHA256
```

See the [Code signing policy](#code-signing-policy) for how release builds are made and signed.

## Uninstall

Installer: uninstall Gdra from Settings › Apps › Installed apps. It asks whether to delete your settings too.

Portable:

1. Turn off "Start with Windows" in Settings, if you turned it on.
2. Quit Gdra from the tray icon.
3. Delete the exe.
4. Delete the folder `%APPDATA%\Gdra`. It holds settings, history and the quarantine.
5. Delete the folder `%LOCALAPPDATA%\Gdra\ffmpeg`, if you downloaded FFmpeg (or remove it first in Settings › Advanced › Media).

## Build from source

```powershell
cargo test
cargo build --release
```

Needs current stable Rust (edition 2024) with the MSVC toolchain. The release steps are in [docs/RELEASE-CHECKLIST.md](docs/RELEASE-CHECKLIST.md).

## Audio and FFmpeg

Gdra converts audio files to MP3 or WAV from the wheel, and shows the container and streams of audio and video files in File info. This uses FFmpeg. Gdra itself does not bundle FFmpeg.

- The first time you use an audio action, Gdra offers to download FFmpeg 9.1 (LGPL-3.0-or-later, about 83 MB) from [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds). The download is checked by SHA-256 and unpacked to `%LOCALAPPDATA%\Gdra\ffmpeg`.
- If ffmpeg is already on `PATH`, Gdra uses it and offers no download. A copy downloaded earlier by Gdra takes precedence over `PATH`.
- Remove the download in Settings › Advanced › Media. That page also shows FFmpeg's licence text. FFmpeg's source is at the link above.

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- Release executables are built only by the [release workflow](.github/workflows/release.yml) on GitHub-hosted runners, from the tagged source in this repository.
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

[MIT](LICENSE). Third-party notices: [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt), also shown in Settings › Advanced.
