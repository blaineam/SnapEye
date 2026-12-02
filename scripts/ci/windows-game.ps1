# Runs the test game in a mode and checks whether SnapEye can capture what it draws.
#   windows-game.ps1 -Dir target/debug -Mode borderless|exclusive|exclusive-legacy [-Hdr]
# What is expected depends on the mode: borderless must be captured; when Windows reports true
# exclusive fullscreen, SnapEye must refuse with an explanation rather than hand back a wrong picture.
param([Parameter(Mandatory = $true)][string]$Dir, [Parameter(Mandatory = $true)][string]$Mode, [switch]$Hdr, [string]$OutDir = 'shots')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'windows-test-lib.ps1')
$snapeye = Join-Path $Dir 'snapeye-cli.exe'
$game = Join-Path $Dir 'testgame.exe'
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$tag = "$Mode$(if ($Hdr) { '-hdr' })"

$primary = Get-Displays $snapeye | Where-Object Primary | Select-Object -First 1
$nits = if ($primary.Hdr) { $primary.Nits } else { 80 }
Write-Host "primary: $($primary.W)x$($primary.H) $($primary.Scale)%$(if ($primary.Hdr) { " HDR, SDR white $nits nits" })"

if ($Mode -eq 'exclusive-legacy') { $env:__COMPAT_LAYER = 'DisableFullscreenOptimizations' }
$gameArgs = @('--mode', $Mode, '--seconds', '40') + $(if ($Hdr) { '--hdr' })
$g = Start-Capture $game $gameArgs "game-$tag"
Remove-Item Env:\__COMPAT_LAYER -ErrorAction SilentlyContinue
try {
    for ($i = 0; $i -lt 40 -and -not ((Test-Path $g.Out) -and (Select-String -Path $g.Out -Pattern 'ready' -Quiet)); $i++) { Start-Sleep -Milliseconds 500; if ($g.Process.HasExited) { break } }
    Write-Host '--- game said'; if (Test-Path $g.Out) { Get-Content $g.Out }; if (Test-Path $g.Err) { Get-Content $g.Err }
    if (-not ((Test-Path $g.Out) -and (Select-String -Path $g.Out -Pattern 'ready' -Quiet))) { Fail 'the test game did not start drawing'; Finish }
    Start-Sleep -Seconds 2

    # Expected greys. SDR: 25/50/100%. HDR: linear 0.5, 1.0, 4.0, scaled by 80/white and tone-mapped.
    function Srgb([double]$l) { $l = [math]::Min(1.0, [math]::Max(0.0, $l)); if ($l -le 0.0031308) { return [int][math]::Round(255 * 12.92 * $l) }; [int][math]::Round(255 * (1.055 * [math]::Pow($l, 1 / 2.4) - 0.055)) }
    $want = if ($Hdr) { @(0.5, 1.0, 4.0) | ForEach-Object { Srgb ($_ * 80.0 / $nits) } } else { @(64, 128, 255) }
    # Magenta is (1,0,1) in the game's own units, so in HDR it scales like the patches.
    $m = if ($Hdr) { Srgb (1.0 * 80.0 / $nits) } else { 255 }
    $mag = @($m, 0, $m)

    function Sample([string]$File, [int]$W, [int]$H, [string]$What) {
        $cy = [int]($H * 0.5)
        $px = @(); foreach ($i in 0..2) { $px += , (Get-Px $File ([int]($W * (2 + 3 * $i) / 10)) $cy) }
        $bg = Get-Px $File ([int]($W * 0.05)) ([int]($H * 0.05))
        $allBlack = (@($px + , $bg | ForEach-Object { ($_[0] + $_[1] + $_[2]) -eq 0 }) -notcontains $false)
        $good = (Near $bg $mag 6) -and (Near $px[0] @($want[0], $want[0], $want[0]) 8) -and (Near $px[1] @($want[1], $want[1], $want[1]) 8) -and (Near $px[2] @($want[2], $want[2], $want[2]) 8)
        Write-Host "  $What : background $($bg -join ',') patches $(($px | ForEach-Object { $_ -join ',' }) -join ' | ') (wanted grey $($want -join '/'))"
        return @{ Good = $good; Black = $allBlack }
    }

    $fsLine = (& $snapeye list | Where-Object { $_ -like 'Fullscreen:*' })
    Write-Host "windows says: $fsLine"
    $exclusive = $fsLine -like '*exclusive*'

    function Sample([string]$File, [int]$W, [int]$H, [string]$What) {
        $cy = [int]($H * 0.5)
        $px = @(); foreach ($i in 0..2) { $px += , (Get-Px $File ([int]($W * (2 + 3 * $i) / 10)) $cy) }
        $bg = Get-Px $File ([int]($W * 0.05)) ([int]($H * 0.05))
        Write-Host "  $What : background $($bg -join ',') patches $(($px | ForEach-Object { $_ -join ',' }) -join ' | ') (wanted background $($mag -join ',') grey $($want -join '/'))"
        return ((Near $bg $mag 6) -and (Near $px[0] @($want[0], $want[0], $want[0]) 8) -and (Near $px[1] @($want[1], $want[1], $want[1]) 8) -and (Near $px[2] @($want[2], $want[2], $want[2]) 8))
    }

    if ($exclusive -and $Mode -eq 'exclusive') {
        # True exclusive fullscreen (flip-model swap chain): no screenshot tool can see it without
        # hooking the game. SnapEye must say so, not return a picture of the wallpaper or black.
        $shot = "$OutDir/game-$tag-display.png"
        $said = (& $snapeye shot --display $primary.Index -o $shot 2>&1 | Out-String)
        Check (($LASTEXITCODE -ne 0) -and ($said -match 'exclusive fullscreen')) "exclusive fullscreen is refused with an explanation ($Mode)" "exclusive fullscreen was not refused clearly ($Mode): $said"
        Write-Host "  SnapEye said: $($said.Trim())"
        $win = Get-Windows $snapeye | Where-Object { $_.Title -eq 'SnapEye Test Game' } | Select-Object -First 1
        $id = if ($win) { $win.Id } else { 0 }
        if ($id) {
            $said = (& $snapeye shot --window $id -o "$OutDir/game-$tag-window.png" 2>&1 | Out-String)
            Check (($LASTEXITCODE -ne 0) -and ($said -match 'exclusive fullscreen')) "the game's window is refused with an explanation too" "window capture of an exclusive game was not refused: $said"
        }
    } elseif ($exclusive) {
        # Windows reports exclusive, but fullscreen optimisations may still compose the game. Either
        # outcome is acceptable, a wrong picture is not.
        $shot = "$OutDir/game-$tag-display.png"
        Remove-Item $shot -ErrorAction SilentlyContinue
        $said = (& $snapeye shot --display $primary.Index -o $shot 2>&1 | Out-String)
        if ($LASTEXITCODE -ne 0) {
            Check ($said -match 'exclusive fullscreen') "reported as exclusive and refused with an explanation ($Mode)" "refused without the explanation ($Mode): $said"
        } else {
            $img = [System.Drawing.Bitmap]::new((Resolve-Path $shot).Path); $w = $img.Width; $h = $img.Height; $img.Dispose()
            Check (Sample $shot $w $h 'display capture') "reported as exclusive but composed by Windows, and captured exactly ($Mode)" "reported as exclusive and returned a WRONG picture ($Mode)"
        }
    } else {
        # Everything else (borderless, and legacy modes Windows composes) must be captured exactly.
        $shot = "$OutDir/game-$tag-display.png"
        & $snapeye shot --display $primary.Index -o $shot | Out-Null
        if (Test-Path $shot) {
            $img = [System.Drawing.Bitmap]::new((Resolve-Path $shot).Path); $w = $img.Width; $h = $img.Height; $img.Dispose()
            Check (Sample $shot $w $h 'display capture') "display capture shows the game ($Mode)" "display capture does not match what the game drew ($Mode)"
        } else { Fail "display capture failed ($Mode)" }
        $win = Get-Windows $snapeye | Where-Object { $_.Title -eq 'SnapEye Test Game' } | Select-Object -First 1
        if ($win) {
            $shot = "$OutDir/game-$tag-window.png"
            & $snapeye shot --window $win.Id -o $shot | Out-Null
            if (Test-Path $shot) {
                $img = [System.Drawing.Bitmap]::new((Resolve-Path $shot).Path); $w = $img.Width; $h = $img.Height; $img.Dispose()
                Check (Sample $shot $w $h 'window capture') "window capture shows the game ($Mode)" "window capture does not match ($Mode)"
            } else { Fail "window capture failed ($Mode)" }
        } else { Fail "the game's window is not in SnapEye's window list ($Mode)" }
    }
} finally {
    if (-not $g.Process.HasExited) { Stop-Process -Id $g.Process.Id -Force }
}
Finish
