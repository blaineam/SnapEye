# Records an animated test game (a white bar sweeping at 300 px/s) in several ways and checks each
# MP4 by decoding it: size, frame count, frame spacing, and that the picture really moves.
param([Parameter(Mandatory = $true)][string]$Dir, [string]$OutDir = 'shots')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'windows-test-lib.ps1')
$snapeye = Join-Path $Dir 'snapeye-cli.exe'; $probe = Join-Path $Dir 'probe.exe'
$game = Join-Path $Dir 'testgame.exe'; $synth = Join-Path $Dir 'synth.exe'
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$desktop = [Environment]::GetFolderPath('Desktop')

function Start-Game([bool]$Animate) {
    $a = @('--mode', 'borderless', '--seconds', '120'); if ($Animate) { $a += '--animate' }
    $g = Start-Capture $game $a "vgame-$Animate"
    for ($i = 0; $i -lt 40 -and -not ((Test-Path $g.Out) -and (Select-String -Path $g.Out -Pattern 'ready' -Quiet)); $i++) { Start-Sleep -Milliseconds 500 }
    Start-Sleep -Seconds 2
    return $g
}

# Record with the given arguments, then probe the result. Both must succeed.
function Rec([string]$Name, [string[]]$RecordArgs, [string[]]$ProbeArgs) {
    $file = "$OutDir/$Name.mp4"
    Remove-Item $file -ErrorAction SilentlyContinue
    $said = (& $snapeye record @RecordArgs -o $file 2>&1 | Out-String).Trim()
    $flat = $said -replace '\r?\n', ' | '
    Write-Host "[$Name] $flat"
    Check (($LASTEXITCODE -eq 0) -and ($said -match 'recorded')) "${Name}: recorded" "${Name}: recording failed: $said"
    if (-not (Test-Path $file)) { Fail "${Name}: no file was written"; return }
    $p = (& $probe $file @ProbeArgs 2>&1 | Out-String).Trim()
    $p -split "`r?`n" | ForEach-Object { Write-Host "    $_" }
    Check ($LASTEXITCODE -eq 0) "${Name}: the video checks out" "${Name}: the video failed its checks"
}

$g = Start-Game $true
try {
    Rec 'display-30fps' @('--display', '0', '--seconds', '4', '--fps', '30', '--no-cursor', '--audio', 'none') @('--fps', '30', '--seconds', '4', '--size', '1920x1080', '--motion')
    Rec 'region-720p60-software' @('--region', '100,100,1280,720', '--seconds', '3', '--fps', '60', '--no-cursor', '--software', '--audio', 'none') @('--fps', '60', '--seconds', '3', '--size', '1280x720')
    Rec 'region-640x360' @('--region', '100,100,640,360', '--seconds', '3', '--fps', '30', '--no-cursor', '--audio', 'none') @('--fps', '30', '--seconds', '3', '--size', '640x360')
    Rec 'region-odd-size' @('--region', '100,100,641,361', '--seconds', '2', '--fps', '30', '--no-cursor', '--audio', 'none') @('--fps', '30', '--size', '640x360')
    $win = Get-Windows $snapeye | Where-Object { $_.Title -eq 'SnapEye Test Game' } | Select-Object -First 1
    if ($win) {
        Rec 'window' @('--window', "$($win.Id)", '--seconds', '3', '--fps', '30', '--no-cursor', '--audio', 'none') @('--fps', '30', '--seconds', '3', '--motion')
    } else { Fail 'the test game window is not listed' }

    # Start and stop from the global hotkey, as a person would.
    Get-ChildItem $desktop -Filter 'SnapEye *.mp4' -ErrorAction SilentlyContinue | Remove-Item -Force
    $d = Start-Capture $snapeye @('daemon') 'vdaemon'
    for ($i = 0; $i -lt 40 -and -not ((Test-Path $d.Out) -and (Select-String -Path $d.Out -Pattern 'listening' -Quiet)); $i++) { Start-Sleep -Milliseconds 250 }
    & $synth key ctrl+shift+6
    Start-Sleep -Seconds 4
    & $synth key ctrl+shift+6
    for ($i = 0; $i -lt 60 -and -not (Select-String -Path $d.Out -Pattern 'recorded' -Quiet -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Milliseconds 250 }
    Stop-Process -Id $d.Process.Id -Force
    Write-Host '--- daemon said'; Get-Content $d.Out; Get-Content $d.Err
    $vid = Get-ChildItem $desktop -Filter 'SnapEye *.mp4' | Select-Object -First 1
    if ($vid) {
        Copy-Item $vid.FullName "$OutDir/hotkey.mp4"
        $p = (& $probe $vid.FullName '--fps' '60' '--motion' 2>&1 | Out-String).Trim()
        $p -split "`r?`n" | ForEach-Object { Write-Host "    $_" }
        Check ($LASTEXITCODE -eq 0) 'Ctrl+Shift+6 started and stopped a recording that checks out' 'the hotkey recording failed its checks'
    } else { Fail 'Ctrl+Shift+6 produced no video on the Desktop' }
} finally {
    if (-not $g.Process.HasExited) { Stop-Process -Id $g.Process.Id -Force }
}

# A screen that never changes still needs a steady stream of frames.
$g = Start-Game $false
try {
    Rec 'static-screen' @('--display', '0', '--seconds', '3', '--fps', '30', '--no-cursor', '--audio', 'none') @('--fps', '30', '--seconds', '3', '--size', '1920x1080')
} finally {
    if (-not $g.Process.HasExited) { Stop-Process -Id $g.Process.Id -Force }
}
Finish
