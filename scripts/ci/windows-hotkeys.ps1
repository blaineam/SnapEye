# End-to-end check of the global hotkeys: start the daemon, press the real key
# combinations with synthetic input, and confirm screenshots appear on the Desktop.
param([Parameter(Mandatory = $true)][string]$Exe, [Parameter(Mandatory = $true)][string]$Synth)
$ErrorActionPreference = 'Stop'

Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class Keys {
    [DllImport("user32.dll")] static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
    const uint UP = 2;
    public static void Chord(params byte[] vks) {
        foreach (var k in vks) { keybd_event(k, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(40); }
        for (int i = vks.Length - 1; i >= 0; i--) { keybd_event(vks[i], 0, UP, UIntPtr.Zero); System.Threading.Thread.Sleep(40); }
    }
}
'@

$desktop = [Environment]::GetFolderPath('Desktop')
$out = Join-Path $env:RUNNER_TEMP 'daemon.out'
$err = Join-Path $env:RUNNER_TEMP 'daemon.err'
Remove-Item $out, $err -ErrorAction SilentlyContinue
Get-ChildItem $desktop -Filter 'SnapEye *' -ErrorAction SilentlyContinue | Remove-Item -Force

$failures = @()
function Fail($m) { Write-Host "FAIL  $m"; $script:failures += $m }
function Pass($m) { Write-Host "ok    $m" }

$env:SNAPEYE_PICK_READY_FILE = Join-Path $env:RUNNER_TEMP 'hk-pick.ready'
$daemon = Start-Process -FilePath $Exe -ArgumentList 'daemon' -PassThru -NoNewWindow `
    -RedirectStandardOutput $out -RedirectStandardError $err
try {
    for ($i = 0; $i -lt 40 -and -not ((Test-Path $out) -and (Select-String -Path $out -Pattern 'listening' -Quiet)); $i++) { Start-Sleep -Milliseconds 250 }
    if (Select-String -Path $out -Pattern 'listening' -Quiet) { Pass 'daemon registered its hotkeys' } else { Fail 'daemon never reported it was listening'; throw 'no daemon' }

    # A second copy must be refused, naming the shortcut that is taken.
    $second = & $Exe daemon 2>&1 | Out-String
    if ($LASTEXITCODE -ne 0 -and $second -match 'already used by another program') { Pass 'a second daemon is refused with a clear message' } else { Fail "second daemon not refused: $second" }

    # Ctrl+Shift+3 = whole screen.
    [Keys]::Chord(0x11, 0x10, 0x33)
    for ($i = 0; $i -lt 40 -and -not (Get-ChildItem $desktop -Filter 'SnapEye *.png' -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Milliseconds 250 }
    $shots = @(Get-ChildItem $desktop -Filter 'SnapEye *.png' -ErrorAction SilentlyContinue)
    if ($shots.Count -ge 1 -and $shots[0].Length -gt 1000) { Pass "Ctrl+Shift+3 saved $($shots[0].Name) ($($shots[0].Length) bytes)" } else { Fail 'Ctrl+Shift+3 produced no screenshot on the Desktop' }

    # Ctrl+Shift+4 = drag an area: the picker opens, we drag, a file of exactly that size appears.
    Start-Sleep -Seconds 2
    $before = @(Get-ChildItem $desktop -Filter 'SnapEye *.png').Count
    $ready = Join-Path $env:RUNNER_TEMP 'hk-pick.ready'
    Remove-Item $ready -ErrorAction SilentlyContinue
    [Keys]::Chord(0x11, 0x10, 0x34)
    for ($i = 0; $i -lt 120 -and -not (Test-Path $ready); $i++) { Start-Sleep -Milliseconds 250 }
    Start-Sleep -Milliseconds 300
    & $Synth drag 120 140 520 440
    for ($i = 0; $i -lt 40 -and @(Get-ChildItem $desktop -Filter 'SnapEye *.png').Count -le $before; $i++) { Start-Sleep -Milliseconds 250 }
    $new = @(Get-ChildItem $desktop -Filter 'SnapEye *.png' | Sort-Object LastWriteTime | Select-Object -Last 1)
    if (@(Get-ChildItem $desktop -Filter 'SnapEye *.png').Count -gt $before) {
        $img = [System.Drawing.Bitmap]::new($new[0].FullName); $dim = "$($img.Width)x$($img.Height)"; $img.Dispose()
        if ($dim -eq '400x300') { Pass 'Ctrl+Shift+4 then a drag saved a 400x300 picture' } else { Fail "Ctrl+Shift+4 drag saved a $dim picture, wanted 400x300" }
    } else { Fail 'Ctrl+Shift+4 then a drag produced no screenshot' }

    # Ctrl+Shift+5 = pick a window: Esc cancels and saves nothing.
    Start-Sleep -Seconds 2
    $before = @(Get-ChildItem $desktop -Filter 'SnapEye *.png').Count
    Remove-Item $ready -ErrorAction SilentlyContinue
    [Keys]::Chord(0x11, 0x10, 0x35)
    for ($i = 0; $i -lt 120 -and -not (Test-Path $ready); $i++) { Start-Sleep -Milliseconds 250 }
    Start-Sleep -Milliseconds 300
    & $Synth key esc
    Start-Sleep -Seconds 2
    if (@(Get-ChildItem $desktop -Filter 'SnapEye *.png').Count -eq $before -and (Select-String -Path $out -Pattern 'cancelled' -Quiet)) { Pass 'Ctrl+Shift+5 opens the window picker and Esc cancels without saving' } else { Fail 'Ctrl+Shift+5 / Esc behaved unexpectedly' }

    # Holding the keys must not fire repeatedly (MOD_NOREPEAT).
    Start-Sleep -Seconds 2
    $before = @(Get-ChildItem $desktop -Filter 'SnapEye *.png').Count
    [Keys]::Chord(0x11, 0x10, 0x33)
    Start-Sleep -Seconds 4
    $made = @(Get-ChildItem $desktop -Filter 'SnapEye *.png').Count - $before
    if ($made -eq 1) { Pass 'one press makes exactly one screenshot' } else { Fail "one press made $made screenshots" }
} catch {
    if ($_.ToString() -ne 'no daemon') { Fail $_.ToString() }
} finally {
    if (-not $daemon.HasExited) { Stop-Process -Id $daemon.Id -Force }
    Write-Host '--- daemon stdout'; if (Test-Path $out) { Get-Content $out }
    Write-Host '--- daemon stderr'; if (Test-Path $err) { Get-Content $err }
}
$null = New-Item -ItemType Directory -Force -Path 'shots'
Copy-Item (Join-Path $desktop 'SnapEye *.png') -Destination 'shots' -ErrorAction SilentlyContinue
# Be explicit: PowerShell would otherwise exit with the last native command's code,
# and the "second daemon is refused" check above ends with a deliberate failure.
if ($failures.Count -gt 0) { exit 1 }
exit 0
