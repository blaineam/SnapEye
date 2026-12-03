# Records a short clip with sound, then cuts pieces out of it with `snapeye trim`: one that starts
# on a keyframe (must copy, not re-encode) and one that starts between keyframes (must re-encode).
# Each clip is decoded by `probe`: length within one frame of the plan, starts at zero, the
# picture still moves, and the sound is there and as long as the picture.
param([Parameter(Mandatory = $true)][string]$Dir, [string]$OutDir = 'shots')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'windows-test-lib.ps1')
$snapeye = Join-Path $Dir 'snapeye-cli.exe'; $probe = Join-Path $Dir 'probe.exe'
$game = Join-Path $Dir 'testgame.exe'
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$src = "$OutDir/trim-source.mp4"
Remove-Item $src -ErrorAction SilentlyContinue

$g = Start-Capture $game @('--mode', 'borderless', '--animate', '--seconds', '120') 'tgame'
for ($i = 0; $i -lt 40 -and -not ((Test-Path $g.Out) -and (Select-String -Path $g.Out -Pattern 'ready' -Quiet)); $i++) { Start-Sleep -Milliseconds 500 }
Start-Sleep -Seconds 2
try {
    $said = (& $snapeye record --display 0 --fps 30 --no-cursor --seconds 10 --audio system -o $src 2>&1 | Out-String).Trim()
    Write-Host $said
    Check (($LASTEXITCODE -eq 0) -and (Test-Path $src)) 'recorded the source clip' "recording failed: $said"
} finally {
    if (-not $g.Process.HasExited) { Stop-Process -Id $g.Process.Id -Force }
}
if (-not (Test-Path $src)) { Finish }

$info = (& $snapeye trim $src --info 2>&1 | Out-String).Trim()
Write-Host $info
Check ($info -match 'keyframes: ([\d\. ]+)') 'the keyframes can be listed' 'no keyframe list'
$keys = @(); if ($info -match 'keyframes: ([\d\. ]+)') { $keys = @($Matches[1].Trim() -split '\s+' | ForEach-Object { [double]$_ }) }
Check ($keys.Count -ge 1 -and $keys[0] -le 0.05) 'the first picture is a keyframe' "the first keyframe is at $($keys[0])"
$duration = 0; if ($info -match 'video: .*?, ([\d\.]+)s,') { $duration = [double]$Matches[1] }
Check ($duration -gt 8) "the source is $duration s long" "the source is only $duration s long"

function Cut([string]$Name, [double]$Start, [double]$End, [string]$Method) {
    $out = "$OutDir/$Name.mp4"
    Remove-Item $out -ErrorAction SilentlyContinue
    $said = (& $snapeye trim $src --start $Start --end $End -o $out 2>&1 | Out-String).Trim()
    $said -split "`r?`n" | ForEach-Object { Write-Host "[$Name] $_" }
    Check (($LASTEXITCODE -eq 0) -and (Test-Path $out)) "${Name}: trimmed" "${Name}: trim failed: $said"
    if (-not (Test-Path $out)) { return }
    Check ($said -match "plan: $Method ") "${Name}: planned as $Method" "${Name}: expected a $Method plan, got: $said"
    if ($said -notmatch 'length=([\d\.]+)') { Fail "${Name}: no length in the plan"; return }
    $len = [double]$Matches[1]
    $p = (& $probe $out --fps 30 --length $len --seconds $len --audio-streams 1 --motion 2>&1 | Out-String).Trim()
    $p -split "`r?`n" | ForEach-Object { Write-Host "    $_" }
    Check ($LASTEXITCODE -eq 0) "${Name}: the clip checks out" "${Name}: the clip failed its checks"
}

# Starts on a keyframe: the second one if the encoder made one, else the start of the file.
$k = if ($keys.Count -ge 2) { $keys[1] } else { 0.0 }
Cut 'trim-copy' $k ($k + 4) 'copy'
Cut 'trim-copy-from-start' 0 3 'copy'
# Starts a third of a second after a keyframe: no keyframe to start from, so it re-encodes.
$s = $k + 0.37
Cut 'trim-reencode' $s ($s + 3) 'reencode'
# Takes the tail, ending where the video ends.
Cut 'trim-tail' ($duration - 3.0 + 0.2) $duration 'reencode'

# A bad range is refused with a message, and writes nothing.
$bad = "$OutDir/trim-bad.mp4"
$said = (& $snapeye trim $src --start 5 --end 4 -o $bad 2>&1 | Out-String).Trim()
Check (($LASTEXITCODE -ne 0) -and -not (Test-Path $bad)) 'an end before the start is refused' "a bad range was accepted: $said"
Finish
