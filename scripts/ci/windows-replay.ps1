# Tests the replay buffer: it keeps only the last N seconds, saves a file of the right length that
# decodes, the picture moves steadily across the joins between stored pieces, the sound is there and
# in sync with the picture, and recording carries on after a save.
#   windows-replay.ps1 -Dir target/debug [-OutDir shots]
param([Parameter(Mandatory = $true)][string]$Dir, [string]$OutDir = 'shots')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'windows-test-lib.ps1')
$snapeye = Join-Path $Dir 'snapeye-cli.exe'; $probe = Join-Path $Dir 'probe.exe'
$game = Join-Path $Dir 'testgame.exe'
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$trigger = Join-Path $OutDir 'go.flag'
Remove-Item $trigger -ErrorAction SilentlyContinue

$g = Start-Capture $game @('--mode', 'borderless', '--animate', '--seconds', '300', '--flash-trigger', $trigger) 'rgame'
for ($i = 0; $i -lt 40 -and -not ((Test-Path $g.Out) -and (Select-String -Path $g.Out -Pattern 'ready' -Quiet)); $i++) { Start-Sleep -Milliseconds 500 }
Start-Sleep -Seconds 2

# Run `snapeye replay` with these arguments and wait for it. If $FlashAfter is set, fire the
# game's flash-and-beep that many seconds after the buffer starts. Returns what it printed.
function Replay([string]$Name, [string[]]$ReplayArgs, [double]$RunSeconds, [double]$FlashAfter = -1) {
    Remove-Item "$OutDir/$Name*.mp4", $trigger -ErrorAction SilentlyContinue
    $c = Start-Capture $snapeye (@('replay', '--display', '0', '--no-cursor') + $ReplayArgs + @('-o', "$OutDir/$Name.mp4")) "replay-$Name"
    for ($i = 0; $i -lt 120 -and -not ((Test-Path $c.Out) -and (Select-String -Path $c.Out -Pattern 'replay buffer running' -Quiet -ErrorAction SilentlyContinue)); $i++) { Start-Sleep -Milliseconds 250 }
    if ($FlashAfter -ge 0) { Start-Sleep -Milliseconds ([int]($FlashAfter * 1000)); New-Item -ItemType File -Path $trigger | Out-Null }
    $said = Wait-Capture $c ([int]($RunSeconds + 60))
    Remove-Item $trigger -ErrorAction SilentlyContinue
    Write-Host "[$Name] $($said -replace '\r?\n', ' | ')"
    Check (($c.Process.ExitCode -eq 0) -and ($said -match 'saved ')) "${Name}: saved" "${Name}: did not save: $said"
    return $said
}
function Probe([string]$File, [string[]]$ProbeArgs, [string]$Label) {
    if (-not (Test-Path $File)) { Fail "${Label}: no file was written"; return }
    $p = (& $probe $File @ProbeArgs 2>&1 | Out-String).Trim()
    $p -split "`r?`n" | ForEach-Object { Write-Host "    $_" }
    Check ($LASTEXITCODE -eq 0) "${Label}: the saved file checks out" "${Label}: the saved file failed its checks"
}

try {
    # The picture: 14 s of the moving bar through a buffer that keeps 8, so everything older than 8 s
    # (plus up to one stored piece) must be gone, and the bar must still move steadily across the
    # joins between pieces.
    [void](Replay 'picture' @('--fps', '30', '--audio', 'none', '--keep', '8', '--for', '14') 14)
    Probe "$OutDir/picture.mp4" @('--fps', '30', '--size', '1920x1080', '--motion', '--min-length', '8', '--max-length', '10') 'picture'

    # Sound and picture: a flash and a beep that start together, in the middle of the kept time.
    # Triggered 6.5 s in, they happen 8 s after the buffer started, 6 s before the save at 14 s.
    [void](Replay 'sound' @('--fps', '30', '--audio', 'system', '--keep', '8', '--for', '14') 14 6.5)
    Probe "$OutDir/sound.mp4" @('--fps', '30', '--motion', '--audio-streams', '1', '--tone', '440', '--sync', '--min-length', '8', '--max-length', '10') 'sound'

    # Saving does not stop the buffer: two saves from one run, each its own length.
    [void](Replay 'twice' @('--fps', '30', '--audio', 'none', '--keep', '6', '--save-at', '7,13') 13)
    Probe "$OutDir/twice-1.mp4" @('--fps', '30', '--motion', '--min-length', '6', '--max-length', '8') 'first save'
    Probe "$OutDir/twice-2.mp4" @('--fps', '30', '--motion', '--min-length', '6', '--max-length', '8') 'second save (the buffer kept recording)'
    if ((Test-Path "$OutDir/twice-1.mp4") -and (Test-Path "$OutDir/twice-2.mp4")) {
        Check ((Get-FileHash "$OutDir/twice-1.mp4").Hash -ne (Get-FileHash "$OutDir/twice-2.mp4").Hash) 'the two saves are different moments' 'the two saves are identical'
    }

    # System sound and microphone on two tracks, as the recorder does.
    $said = Replay 'tracks' @('--fps', '30', '--audio', 'both', '--separate-tracks', '--keep', '6', '--for', '10') 10 4
    if ($said -match 'audio system, microphone') {
        Pass 'two separate audio tracks were saved'
        Probe "$OutDir/tracks.mp4" @('--fps', '30', '--audio-streams', '2', '--tone', '440', '--tone-stream', '0', '--sync', '--min-length', '6', '--max-length', '8') 'tracks'
    } elseif ($said -match 'audio system \+ microphone') {
        Write-Host 'NOTE  the MP4 writer refused two audio tracks, so one mixed track was saved'
        Probe "$OutDir/tracks.mp4" @('--fps', '30', '--audio-streams', '1', '--tone', '440', '--sync', '--min-length', '6', '--max-length', '8') 'tracks (mixed)'
    } else { Fail "could not tell how many audio tracks were saved: $said" }

    # Game mode is a valid way to run the buffer too.
    [void](Replay 'gamemode' @('--game-mode', '--audio', 'none', '--keep', '6', '--for', '11') 11)
    Probe "$OutDir/gamemode.mp4" @('--min-length', '6', '--max-length', '8') 'game mode'

    # Asking for nonsense is refused with a reason, not a crash.
    $bad = (& $snapeye replay --display 99 --for 1 --audio none 2>&1 | Out-String)
    Check (($LASTEXITCODE -ne 0) -and ($bad -match 'no display')) 'a display that does not exist is refused with a reason' "a bad display was not refused clearly: $bad"
} finally {
    if (-not $g.Process.HasExited) { Stop-Process -Id $g.Process.Id -Force }
}
Finish
