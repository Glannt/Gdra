# Release checklist

Every step must pass before a tag becomes a GitHub Release. Patch tags without a Release run steps 1, 2 and 4 only.

| # | Step | Command / check | Pass when |
|---|---|---|---|
| 1 | Tests | `cargo test` | All pass |
| 2 | Release build | `cargo build --release` | No warnings |
| 3 | Memory | `$env:GDRA_EXE = "$PWD\target\release\gdra.exe"`, then `cargo test --test window_tests -- --ignored measure --nocapture --test-threads=1`. It runs on an invisible desktop. | Private working set / private bytes in MB at most: tray 3 / 4, window 5 / 7, image preview 8 / 10, wheel 5 / 7. The exe is at most 18 MB. |
| 4 | Dependencies | `cargo audit` | 0 vulnerabilities. Every warning is explained in the changelog or is not in the Windows build (`cargo tree --target x86_64-pc-windows-msvc -i <crate>`). |
| 5 | Security self-test | `cargo test --test security_tests` | All red-team payloads flagged, clean images pass |
| 6 | Secrets | `git ls-files` grep for tokens and keys | Nothing found |
| 7 | Licences | `pwsh scripts/third-party-licenses.ps1` (writes `THIRD-PARTY-LICENSES.txt`) | No GPL-only or AGPL crate in the Windows build |
| 8 | Version | `Cargo.toml` version = tag; `CHANGELOG.md` entry with Added / Fixed / Known limitations | Matches |
| 9 | Package | `dist/Gdra-vX.Y.Z-windows-x64.exe` (the release exe, no zip) and its `.sha256`. `THIRD-PARTY-LICENSES.txt` at the repo root is regenerated (step 7) and committed: the exe carries it (General › About) and the Release attaches it. | Explorer › Properties › Details shows the version |
| 10 | Smoke run | The packaged exe with `--isolated --data <empty folder>` starts and shows its window (step 3 does this with the release exe) | Window appears |
| 10a | Audio smoke: wheel MP3 on a WAV | Wheel › MP3 on a WAV file: a suffixed `.mp3` appears next to the source, plays, and the source is unchanged. With no ffmpeg on `PATH` and none downloaded, the download offer appears. | Output plays |
| 10b | Explorer menu | Turn it on, convert an image from the right-click menu, turn it off. Again with the installer: uninstall while it is on. | One new file; no "Gdra" entry is left |
| 11 | Publish | See below: `scripts/release.ps1` signs the tag, a push of it starts the workflow | Release page lists both files |

Installer shipped in v0.3.5. Not done yet: code signing (waiting for SignPath approval), auto-update.

## How a release is published (from v0.3.3)

1. Run steps 1–8 locally.
2. Bump the version, commit, push `main`.
3. Connect the drive with the release key and sign the tag: `pwsh scripts/release.ps1 -ReleaseKey G:\auth_codes\gdra\gdra-release.key`. It asks for the password of the key, checks the tag and prints the push command. Run that.
4. `.github/workflows/release.yml` refuses a tag that this key did not sign. Then it builds the exe on GitHub-hosted Windows, runs the tests, checks that the exe version matches the tag, then creates the Release with the exe, `.sha256` and `THIRD-PARTY-LICENSES.txt`. The notes come from the version's `CHANGELOG.md` section.
5. Signing: once SignPath Foundation approves the project, add these in GitHub › Settings › Secrets and variables › Actions:
   - Secret `SIGNPATH_API_TOKEN`.
   - Variables `SIGNPATH_ORGANIZATION_ID`, `SIGNPATH_PROJECT_SLUG`, `SIGNPATH_SIGNING_POLICY_SLUG`.
   From then on, each tag waits for the signing request to be approved in SignPath (up to 1 hour), and the Release gets the signed exe.

The release key is an Ed25519 SSH key with a password. It stays with the owner, never in the repository, in CI or in a chat. Its public half is in `.github/allowed_signers`. For a new key: `ssh-keygen -t ed25519 -f <file>`, then replace that line. Tags up to v0.4.1 are not signed.

The repository uses SHA-256 object ids, so it needs Git 2.30 or later, and CI fetches by ref instead of with `actions/checkout`.
