#requires -Version 7
# Makes the signed tag vX.Y.Z that a release needs; .github/workflows/release.yml publishes nothing without it.
#   pwsh scripts/release.ps1 -ReleaseKey G:\auth_codes\gdra\gdra-release.key
# Only the path of the key is used here; ssh-keygen reads it and asks for its password. Pushes nothing.
param([Parameter(Mandatory)][string]$ReleaseKey)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
if (-not (Test-Path -LiteralPath $ReleaseKey -PathType Leaf)) { throw "No release key at $ReleaseKey. Is the drive connected?" }
Set-Location (Split-Path $PSScriptRoot)
if (git status --porcelain) { throw 'There are changes that are not committed.' }
if ((git branch --show-current) -ne 'main') { throw 'Releases are made from main.' }
$version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "(\d+\.\d+\.\d+)"').Groups[1].Value
if (-not $version) { throw 'No version X.Y.Z in Cargo.toml.' }
$tag = "v$version"
if (-not (Select-String -Path CHANGELOG.md -Pattern "^## $([regex]::Escape($tag))\b" -Quiet)) { throw "CHANGELOG.md has no section $tag." }
if (git tag --list $tag) { throw "$tag is there already; raise the version." }
git -c gpg.format=ssh -c "user.signingkey=$ReleaseKey" tag -s $tag -m "Gdra $tag"
try { git -c gpg.format=ssh -c gpg.ssh.allowedSignersFile=.github/allowed_signers verify-tag $tag }
catch { git tag -d $tag; throw "This is not the key in .github/allowed_signers; $tag was removed again." }
"$tag is signed. Publish it with:  git push origin main $tag"
