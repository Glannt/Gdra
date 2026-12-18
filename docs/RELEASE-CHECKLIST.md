# Release checklist

Every step must pass before a tag becomes a GitHub Release. Patch tags without a Release run steps 1, 2 and 4 only.

| # | Step | Command / check | Pass when |
|---|---|---|---|
| 1 | Tests | `cargo test` | All pass |
| 2 | Release build | `cargo build --release` | No warnings |
| 3 | Memory | `pwsh scripts/measure-memory.ps1` | Visible and minimized both under 30 MB (Task Manager "Memory") |
| 4 | Dependencies | `cargo audit` | 0 vulnerabilities. Every warning is explained in the changelog or is not in the Windows build (`cargo tree --target x86_64-pc-windows-msvc -i <crate>`). |
| 5 | Security self-test | `cargo test --test security_tests` | All red-team payloads flagged, clean images pass |
| 6 | Secrets | `git ls-files` grep for tokens and keys | Nothing found |
| 7 | Licences | `pwsh scripts/third-party-licenses.ps1` (writes `THIRD-PARTY-LICENSES.txt`) | No GPL-only or AGPL crate in the Windows build |
| 8 | Version | `Cargo.toml` version = tag; `CHANGELOG.md` entry with Added / Fixed / Known limitations | Matches |
| 9 | Package | `dist/Gdra-vX.Y.Z-windows-x64.exe` (the release exe, no zip) and its `.sha256`. `THIRD-PARTY-LICENSES.txt` at the repo root is regenerated (step 7) and committed: the exe carries it (Settings › Advanced) and the Release attaches it. | Explorer › Properties › Details shows the version |
| 10 | Smoke run | The packaged exe with `--isolated` starts and shows its window (step 3 does this) | Window appears |
| 11 | Publish | `git tag -a vX.Y.Z`, push, `gh release create vX.Y.Z <exe> <sha256> THIRD-PARTY-LICENSES.txt --notes-file <notes>` | Release page lists both files |

Not done yet (planned for v0.7.0): code signing, installer, auto-update.
