# Gdra

Drag files, tap Shift, drop them on an action. Gdra converts, compresses, edits, zips and checks files on Windows, offline.

![Gdra in dark mode: the Images page after converting six pictures to WebP, with the wheel of actions open beside it](docs/images/hero.webp)

![Animation: three pictures are dragged from a folder to the wheel and dropped on WebP. A notice reports three converted images. Undo takes the results away again](docs/images/demo.webp)

The [latest release](https://github.com/Glannt/Gdra/releases/latest) has a longer video that goes through every page.

[Download](#download) · [Explorer menu](#explorer-menu) · [Audio and FFmpeg](#audio-and-ffmpeg) · [Uninstall](#uninstall) · [Build from source](#build-from-source) · [Privacy policy](#privacy-policy)

## Why Gdra

- **Offline.** Everything runs on your PC; nothing is uploaded. The only network use is the optional FFmpeg download for audio.
- **Originals are never changed.** Results are new files. Undo moves them to the Recycle Bin.
- **Small while it waits.** Gdra waits in the tray with 1.2 MB of memory after the start and about 2 MB after its windows were used.
- **Only what you want.** Each feature has its own page with a switch. One that is off is also gone from the wheel and the Explorer menu.

<details>
<summary>How the memory was measured</summary>

Release build, all windows closed, private working set (the number Task Manager shows), Windows 11 at 125 % scale. In private bytes it is 1.7 MB after the start and about 3 MB after use. With the wheel open it is about 3 MB, and 3.7 MB in private bytes.

Images are decoded in a separate process that ends after the job. That process needs as much memory as the images do. You can repeat the measurement with step 3 of the [release checklist](docs/RELEASE-CHECKLIST.md).

</details>

## The wheel

Drag files in Explorer and tap Shift: the wheel opens at the pointer. Drop the files on an action. Tap Shift again for the next ring: Convert, Tools, Actions. Hold over a group to open it.

You can also select files and press Ctrl+Alt+Space, then click an action. The wheel shows only what fits the files. You can hide actions, change their order and change the keys.

| Images | A group | A video file | In autumn |
|---|---|---|---|
| ![Wheel for three pictures: JPG, WebP, AVIF and More](docs/images/wheel-convert.webp) | ![The group Compress: high quality, balanced, smallest](docs/images/wheel-group.webp) | ![Wheel for a video: file actions such as copy, move, ZIP and file info](docs/images/wheel-video.webp) | ![The wheel with its autumn look and maple leaves](docs/images/wheel-autumn.webp) |

- **Convert:** pictures to PNG, JPG, WebP, AVIF, BMP, TIFF, GIF, ICO, TGA or QOI. Audio to MP3 or WAV.
- **Tools:** rotate, flip, edit, grayscale, remove metadata, compress.
- **Actions:** show in folder, copy the path or name, open a terminal, copy to, move to, ZIP, extract, file info.

## Images

Convert or compress many pictures at once. Drop files or folders on the page and select one: the preview comes from the real encoder and shows the size before and after. Drag the divider to compare.

| Before | After |
|---|---|
| ![Images page before the job: preview with a divider between original and result, six pictures waiting](docs/images/images-before.webp) | ![Images page after the job: each picture with its new size, and the size saved in all](docs/images/images-after.webp) |

- Input: JPG, PNG, WebP, AVIF, BMP, TIFF, GIF, ICO, TGA, QOI and SVG. Output: all of these except SVG.
- Presets, a size limit, or a target size in KB.
- The pictures here are drawn by a program. They compress further than most photos do.

## Undo and Activity

After each job a notice offers Undo. Activity lists every job with its results, and lets you retry the files that failed.

![Activity page: a list of finished jobs, each with Undo and Show](docs/images/activity.webp)

## Image scan

Images are checked for hidden payloads, scripts in SVG and malformed headers. A dangerous file goes to quarantine, where you can restore or delete it. The scan can also call Microsoft Defender or ClamAV if they are installed. It does not replace an antivirus program.

![A question of Gdra: one file was quarantined, because an archive is hidden behind the picture](docs/images/scan.webp)

## More

| Editor | File info |
|---|---|
| ![Editor: a picture turned by 90 degrees and in grayscale, with the options beside it](docs/images/editor.webp) | ![File info of a photo: type, path, size, dates](docs/images/info.webp) |
| Resize, rotate, flip, grayscale. One picture or many. | Dimensions, camera data, and whether a photo stores its location. Streams of audio and video files. |

- **ZIP:** compress files and folders, extract archives. Two files with the same name are both kept: the second one gets a number.
- **Clipboard to file:** Ctrl+Alt+V saves the copied image or text in the Explorer folder in front.
- **Light and dark, English and Vietnamese.** Gdra follows Windows, or you choose. It works with the keyboard, with screen readers and with high contrast.

| Light | Tiếng Việt |
|---|---|
| ![Images page in light mode](docs/images/light.webp) | ![Images page in Vietnamese, dark mode](docs/images/vietnamese.webp) |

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

Turn it on with the switch on the "Explorer menu" page. It needs no administrator rights. Then right-click a file and choose "Gdra". On Windows 11 it is under "Show more options" (Shift+F10): the first menu there takes only entries of packaged apps, and Gdra is not one.

![Explorer menu page: where to find the menu and what it shows for pictures, audio, ZIP and other files](docs/images/explorer-menu.webp)

- Images: convert to PNG, JPG, WebP or AVIF, compress, edit. Audio: convert to MP3 or WAV. ZIP: extract. Other files and folders: compress to ZIP.
- "All actions…" opens the wheel for the selected files.
- Windows hides the menu when more than 100 files are selected. Use the wheel shortcut then.
- If you move the portable exe, start it once from the new place. The menu then points to it.

## Audio and FFmpeg

Gdra converts audio files to MP3 or WAV from the wheel and the Explorer menu, and shows the container and streams of audio and video files in File info. This uses FFmpeg. Gdra itself does not bundle FFmpeg.

![Audio page: FFmpeg is ready, with its version, licence and source](docs/images/audio.webp)

- The first time you use an audio action, Gdra offers to download FFmpeg 9.1 (LGPL-3.0-or-later, about 83 MB) from [BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds). The download is checked by SHA-256 and unpacked to `%LOCALAPPDATA%\Gdra\ffmpeg`.
- If ffmpeg is already on `PATH`, Gdra uses it and offers no download. A copy downloaded earlier by Gdra takes precedence over `PATH`.
- Remove the download on the Audio page. That page also opens FFmpeg's licence text. FFmpeg's source is at the link above.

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

## How releases are made

- A release starts with a tag that is signed with the release key, an Ed25519 key that stays with the owner. The public half is in [.github/allowed_signers](.github/allowed_signers). Tags up to v0.4.1 are not signed.
- The [release workflow](.github/workflows/release.yml) refuses any other tag, runs the tests and builds the files on GitHub-hosted runners.
- The repository uses SHA-256 object ids. You need Git 2.30 or later to clone it.

To check a tag yourself:

```powershell
git -c gpg.format=ssh -c gpg.ssh.allowedSignersFile=.github/allowed_signers tag -v vX.Y.Z
```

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
