# Measures what recording costs a running game. The test game draws as fast as it can (no wait for the
# screen) and logs how long its frames took; it runs alone, then with a normal recording, then with a
# game-mode recording. Game mode must cost the game less than $MaxSlowdown of its frame rate.
#
# Be honest about what this is: a hosted runner draws the game in software (no GPU), so the game and the
# recorder compete for the same few processor cores, which is far harsher than a real machine where the
# game uses the GPU. The threshold is set from the numbers this script prints (see design/RELEASE-GATE.md).
#   windows-game-mode.ps1 -Dir target/debug [-OutDir shots] [-MaxSlowdown 0.5]
param([Parameter(Mandatory = $true)][string]$Dir, [string]$OutDir = 'shots', [double]$MaxSlowdown = 0.5)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'windows-test-lib.ps1')
$snapeye = Join-Path $Dir 'snapeye-cli.exe'; $probe = Join-Path $Dir 'probe.exe'
$game = Join-Path $Dir 'testgame.exe'
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
Write-Host "processors: $([Environment]::ProcessorCount)"

# One run of the game for 12 s (the first 4 are warm-up, not measured), with the recorder, if any,
# already running. Returns the game's numbers and what the recorder said.
function Run-Game([string]$Name, [string[]]$RecArgs) {
    $log = Join-Path $OutDir "$Name-frames.txt"
    Remove-Item $log -ErrorAction SilentlyContinue
    $rec = $null
    if ($RecArgs) {
        $file = "$OutDir/$Name.mp4"
        $rec = Start-Capture $snapeye (@('record', '--display', '0', '--no-cursor', '--audio', 'none', '--seconds', '20', '-o', $file) + $RecArgs) "gm-rec-$Name"
        for ($i = 0; $i -lt 120 -and -not ((Test-Path $rec.Out) -and (Select-String -Path $rec.Out -Pattern 'recording to' -Quiet -ErrorAction SilentlyContinue)); $i++) { Start-Sleep -Milliseconds 250 }
        Start-Sleep -Seconds 1
    }
    $g = Start-Capture $game @('--mode', 'borderless', '--animate', '--uncapped', '--seconds', '12', '--warmup', '4', '--frame-log', $log) "gm-game-$Name"
    [void]$g.Process.WaitForExit(90000)
    $said = ''
    if ($rec) { $said = Wait-Capture $rec 60 }
    if (-not (Test-Path $log)) { Fail "${Name}: the game wrote no frame log"; return $null }
    $line = (Get-Content $log -Raw).Trim()
    $m = @{}; foreach ($kv in ($line -split '\s+')) { $p = $kv -split '=', 2; if ($p.Count -eq 2) { $m[$p[0]] = [double]$p[1] } }
    Write-Host ("[{0}] game: {1}" -f $Name, $line)
    if ($rec) { Write-Host "[$Name] recorder: $($said -replace '\r?\n', ' | ')" }
    if ($m['frames'] -lt 50) { Fail "${Name}: the game drew only $($m['frames']) frames"; return $null }
    return @{ Fps = $m['fps']; P95 = $m['p95_ms']; Said = $said; File = "$OutDir/$Name.mp4" }
}

$b1 = Run-Game 'baseline-1' $null
$normal = Run-Game 'normal' @('--fps', '60')
$mode = Run-Game 'game-mode' @('--game-mode')
$b2 = Run-Game 'baseline-2' $null
if (-not ($b1 -and $normal -and $mode -and $b2)) { Finish }

$base = ($b1.Fps + $b2.Fps) / 2
$noise = [math]::Abs($b1.Fps - $b2.Fps) / $base
$slowNormal = 1 - $normal.Fps / $base
$slowMode = 1 - $mode.Fps / $base
$table = @(
    '| run | game frames per second | slowdown vs. alone |', '|---|---|---|',
    ('| alone (twice) | {0:N1} and {1:N1} | noise {2:P1} |' -f $b1.Fps, $b2.Fps, $noise),
    ('| with a normal recording | {0:N1} | {1:P1} |' -f $normal.Fps, $slowNormal),
    ('| with a game-mode recording | {0:N1} | {1:P1} |' -f $mode.Fps, $slowMode)
)
$table | ForEach-Object { Write-Host $_ }
if ($env:GITHUB_STEP_SUMMARY) { ($table + '') | Add-Content $env:GITHUB_STEP_SUMMARY }

Check ($normal.Said -match 'recorded') 'the normal recording finished' "the normal recording did not finish: $($normal.Said)"
Check ($mode.Said -match 'recorded' -and $mode.Said -match 'game mode:') 'the game-mode recording finished and said it was in game mode' "game mode did not report: $($mode.Said)"
Check ($mode.Said -match 'overhead: recorder used ([\d.]+)% of one processor core') 'game mode reports its own overhead' "no overhead was reported: $($mode.Said)"
if ($mode.Said -match 'overhead: recorder used ([\d.]+)%') { Write-Host "    game-mode recorder: $($Matches[1])% of one core" }
if ($normal.Said -match 'overhead: recorder used ([\d.]+)%') { Write-Host "    normal recorder:    $($Matches[1])% of one core" }
foreach ($r in @($normal, $mode)) {
    if (Test-Path $r.File) {
        $p = (& $probe $r.File 2>&1 | Out-String).Trim()
        Check ($LASTEXITCODE -eq 0) "$($r.File) decodes" "$($r.File) failed its checks: $p"
    } else { Fail "$($r.File) was not written" }
}
Check ($slowMode -le $MaxSlowdown) ("the game slowed by {0:P1} with game mode (limit {1:P0})" -f $slowMode, $MaxSlowdown) ("game mode slowed the game by {0:P1}, over the limit of {1:P0}" -f $slowMode, $MaxSlowdown)
Finish
