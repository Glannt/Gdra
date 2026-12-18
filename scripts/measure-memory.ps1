# Release gate: Gdra's memory as Task Manager shows it ("Memory" = private working set).
# Starts the release build beside any running Gdra (--isolated: no hooks, nothing saved),
# makes it repaint, minimizes it, and fails if any figure is at or above the limit.
#   pwsh scripts/measure-memory.ps1 [-Exe target\release\image-converter.exe] [-LimitMB 30]
param(
    [string]$Exe = "target\release\image-converter.exe",
    [double]$LimitMB = 30
)
$ErrorActionPreference = "Stop"
Add-Type @"
using System; using System.Runtime.InteropServices;
public class GdraMem {
  [DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
}
"@
function PrivateWs([int]$id) {
    (Get-CimInstance Win32_PerfFormattedData_PerfProc_Process | Where-Object IDProcess -eq $id).WorkingSetPrivate / 1MB
}

$p = Start-Process (Resolve-Path $Exe) -ArgumentList "--isolated" -PassThru
try {
    Start-Sleep 6
    $p.Refresh()
    $h = $p.MainWindowHandle
    # Mouse moves over the window make it repaint, as when someone uses it.
    for ($i = 0; $i -lt 40; $i++) {
        [GdraMem]::SendMessageW($h, 0x200, [IntPtr]0, [IntPtr](((200 + $i * 5) -shl 16) -bor (300 + $i * 10))) | Out-Null
        Start-Sleep -Milliseconds 50
    }
    Start-Sleep 2
    $visible = PrivateWs $p.Id
    [GdraMem]::ShowWindow($h, 6) | Out-Null # minimize
    Start-Sleep 3
    $minimized = PrivateWs $p.Id
} finally {
    Stop-Process -Id $p.Id -Force
}

$ok = $visible -lt $LimitMB -and $minimized -lt $LimitMB
"visible (in use): {0,6:N1} MB" -f $visible
"minimized:        {0,6:N1} MB" -f $minimized
if ($ok) { "PASS: under $LimitMB MB" } else { "FAIL: limit is $LimitMB MB"; exit 1 }
