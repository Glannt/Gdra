# Writes THIRD-PARTY-LICENSES.txt: every crate in the Windows build with its licence and the licence files it ships
# (LICENSE*, COPYING*, NOTICE*, also in vendored C sources such as libwebp). Shipped next to Gdra.exe in each release.
#   pwsh scripts/third-party-licenses.ps1 [-Out dist\THIRD-PARTY-LICENSES.txt]
param([string]$Out = "THIRD-PARTY-LICENSES.txt")
$ErrorActionPreference = "Stop"
$meta = cargo metadata --format-version 1 --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json
$root = $meta.resolve.root
$used = @{}
$byId = @{}
foreach ($n in $meta.resolve.nodes) { $byId[$n.id] = $n }
# Walk from the app crate through normal (not dev) dependencies only.
$todo = [System.Collections.Generic.Stack[string]]::new(); $todo.Push($root)
while ($todo.Count) {
    $id = $todo.Pop(); if ($used[$id]) { continue }; $used[$id] = $true
    foreach ($d in $byId[$id].deps) { if ($d.dep_kinds | Where-Object { $_.kind -ne "dev" }) { $todo.Push($d.pkg) } }
}
$sb = [System.Text.StringBuilder]::new()
[void]$sb.AppendLine("Gdra includes the following third-party software. Their licences are reproduced below.")
[void]$sb.AppendLine("")
foreach ($p in ($meta.packages | Where-Object { $used[$_.id] -and $_.id -ne $root } | Sort-Object name)) {
    [void]$sb.AppendLine(("=" * 78))
    [void]$sb.AppendLine("$($p.name) $($p.version)  -  $($p.license)  -  $($p.repository)")
    $dir = Split-Path $p.manifest_path
    $files = Get-ChildItem $dir -Recurse -Depth 3 -File -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -match '^(LICEN[CS]E|COPYING|NOTICE|AUTHORS|PATENTS)' -and $_.Length -lt 200KB }
    foreach ($f in $files) {
        [void]$sb.AppendLine("--- " + $f.FullName.Substring($dir.Length + 1))
        [void]$sb.AppendLine((Get-Content $f.FullName -Raw))
    }
}
[System.IO.File]::WriteAllText((Join-Path (Get-Location) $Out), $sb.ToString())
"wrote $Out ($((Get-Item $Out).Length / 1KB) KB, $(($meta.packages | Where-Object { $used[$_.id] }).Count - 1) crates)"
