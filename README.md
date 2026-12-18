# Gdra

Gdra is an offline Windows desktop tool for working with files. Everything runs on your PC; nothing is uploaded.

- Convert and compress images. Formats: JPG, PNG, WebP, AVIF, BMP, TIFF, GIF, ICO, TGA, QOI, SVG input. Presets and size estimates.
- Image threat scanner: checks images for hidden payloads, scripts in SVG, and malformed headers. It can also call Microsoft Defender or ClamAV if they are installed.
- Radial wheel and global shortcuts for file actions: zip/extract, copy or move to, copy name/path, file info, clipboard to file, image editor.
- Jobs page: one job at a time, retry failed items.

## Download

Get `Gdra-vX.Y.Z-windows-x64.exe` from [Releases](https://github.com/Glannt/Gdra/releases) and run it. No installer is needed. Windows 10/11 x64.

Each release lists the SHA-256 of the exe. Check it with:

```powershell
Get-FileHash .\Gdra-vX.Y.Z-windows-x64.exe -Algorithm SHA256
```

See the [Code signing policy](#code-signing-policy) for how release builds are made and signed.

## Uninstall

1. Turn off "Start with Windows" in Settings, if you turned it on.
2. Quit Gdra from the tray icon.
3. Delete the exe.
4. Delete the folder `%APPDATA%\Gdra`. It holds settings, history and the quarantine.

## Build from source

```powershell
cargo test
cargo build --release
```

Needs current stable Rust (edition 2024) with the MSVC toolchain. The release steps are in [docs/RELEASE-CHECKLIST.md](docs/RELEASE-CHECKLIST.md).

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).

- Release executables are built only by the [release workflow](.github/workflows/release.yml) on GitHub-hosted runners, from the tagged source in this repository.
- Every signing request is approved by hand.
- Only Gdra's own binaries are signed.

Team roles:
- Committers and reviewers: [Glannt](https://github.com/Glannt)
- Approvers: [Glannt](https://github.com/Glannt)

## Privacy policy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

Gdra has no telemetry and no update check. Settings and history are stored only in `%APPDATA%\Gdra`.

## License

[MIT](LICENSE). Third-party notices: [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt), also shown in Settings › Advanced.
