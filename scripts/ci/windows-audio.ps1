# Records an animated test game with sound in several ways and checks each MP4 by decoding it:
# the number of audio tracks, that audio runs as long as video, that a known tone is in the right
# track, and that sound and picture start together.
param([Parameter(Mandatory = $true)][string]$Dir, [string]$OutDir = 'shots')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'windows-test-lib.ps1')
$snapeye = Join-Path $Dir 'snapeye-cli.exe'; $probe = Join-Path $Dir 'probe.exe'
$game = Join-Path $Dir 'testgame.exe'; $tone = Join-Path $Dir 'tone.exe'
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$trigger = Join-Path $OutDir 'go.flag'
Remove-Item $trigger -ErrorAction SilentlyContinue

$g = Start-Capture $game @('--mode', 'borderless', '--animate', '--seconds', '240', '--flash-trigger', $trigger) 'agame'
for ($i = 0; $i -lt 40 -and -not ((Test-Path $g.Out) -and (Select-String -Path $g.Out -Pattern 'ready' -Quiet)); $i++) { Start-Sleep -Milliseconds 500 }
Start-Sleep -Seconds 2

# Record `$Seconds`; if `$Flash`, fire the game's flash-and-beep a second in. Returns the summary text.
function Rec([string]$Name, [string[]]$RecordArgs, [double]$Seconds, [bool]$Flash, [string[]]$ProbeArgs, [scriptblock]$Extra = $null) {
    $file = "$OutDir/$Name.mp4"
    Remove-Item $file, $trigger -ErrorAction SilentlyContinue
    $c = Start-Capture $snapeye (@('record', '--display', '0', '--fps', '30', '--no-cursor', '--seconds', "$Seconds") + $RecordArgs + @('-o', $file)) "rec-$Name"
    # Wait until the recorder says it has started (a slow machine can take seconds), then a second more.
    for ($i = 0; $i -lt 120 -and -not ((Test-Path $c.Out) -and (Select-String -Path $c.Out -Pattern 'recording to' -Quiet -ErrorAction SilentlyContinue)); $i++) { Start-Sleep -Milliseconds 250 }
    Start-Sleep -Seconds 1
    if ($Flash) { New-Item -ItemType File -Path $trigger | Out-Null }
    if ($Extra) { & $Extra }
    $said = Wait-Capture $c ([int]($Seconds + 30))
    Remove-Item $trigger -ErrorAction SilentlyContinue
    $flat = $said -replace '\r?\n', ' | '
    Write-Host "[$Name] $flat"
    Check (($c.Process.ExitCode -eq 0) -and ($said -match 'recorded')) "${Name}: recorded" "${Name}: recording failed: $said"
    if (-not (Test-Path $file)) { Fail "${Name}: no file was written"; return $said }
    $p = (& $probe $file @ProbeArgs 2>&1 | Out-String).Trim()
    $p -split "`r?`n" | ForEach-Object { Write-Host "    $_" }
    Check ($LASTEXITCODE -eq 0) "${Name}: the video checks out" "${Name}: the video failed its checks"
    return $said
}

try {
    # System sound, with a beep and a flash a second and a half after the trigger.
    [void](Rec 'system-sync' @('--audio', 'system') 6 $true @('--fps', '30', '--seconds', '6', '--audio-streams', '1', '--tone', '440', '--sync'))

    # Nothing is playing: loopback sends no packets, so silence has to be filled in and stay on the clock.
    [void](Rec 'system-quiet' @('--audio', 'system') 4 $false @('--fps', '30', '--seconds', '4', '--audio-streams', '1', '--silent-stream', '0'))

    # The microphone alone (the virtual mic may be silent: timing is what is checked).
    [void](Rec 'mic' @('--audio', 'mic') 3 $false @('--fps', '30', '--seconds', '3', '--audio-streams', '1'))

    # Both, mixed into one track.
    [void](Rec 'both-mixed' @('--audio', 'both') 6 $true @('--fps', '30', '--seconds', '6', '--audio-streams', '1', '--tone', '440', '--sync'))

    # Both, asked to be kept apart. The MP4 writer may refuse two audio tracks and fall back to one.
    $said = Rec 'both-separate' @('--audio', 'both', '--separate-tracks') 6 $true @() 
    if ($said -match 'audio: 2 tracks') {
        Pass 'the MP4 took two separate audio tracks'
        $p = (& $probe "$OutDir/both-separate.mp4" '--fps' '30' '--audio-streams' '2' '--tone' '440' '--tone-stream' '0' '--sync' 2>&1 | Out-String).Trim()
        $p -split "`r?`n" | ForEach-Object { Write-Host "    $_" }
        Check ($LASTEXITCODE -eq 0) 'two tracks: system carries the tone, in sync' 'two-track file failed its checks'
    } elseif ($said -match 'audio: 1 track') {
        Write-Host 'NOTE  the MP4 writer refused two audio tracks, so SnapEye fell back to one mixed track'
        $p = (& $probe "$OutDir/both-separate.mp4" '--fps' '30' '--audio-streams' '1' '--tone' '440' '--sync' 2>&1 | Out-String).Trim()
        $p -split "`r?`n" | ForEach-Object { Write-Host "    $_" }
        Check ($LASTEXITCODE -eq 0) 'fell back to one mixed track that still checks out' 'fallback file failed its checks'
    } else { Fail 'could not tell how many audio tracks were written' }

    # A longer take with a steady tone: does audio stay on the clock (no drift or gaps)?
    [void](Rec 'long-tone' @('--audio', 'system') 20 $false @('--fps', '30', '--seconds', '20', '--audio-streams', '1', '--tone', '440') { Start-Process $tone -ArgumentList '440', '17' -NoNewWindow | Out-Null })
} finally {
    if (-not $g.Process.HasExited) { Stop-Process -Id $g.Process.Id -Force }
}
Finish
