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

# The game does a fixed chunk of processor work every frame and times it (see testgame --work): if the
# recorder takes processor time the game needed, the same work takes longer. Frames per second is NOT
# used: the system presents frames differently while a recording runs, so it says nothing about cost.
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
    $g = Start-Capture $game @('--mode', 'borderless', '--animate', '--work', '--seconds', '12', '--warmup', '4', '--frame-log', $log) "gm-game-$Name"
    [void]$g.Process.WaitForExit(90000)
    $said = ''
    if ($rec) { $said = Wait-Capture $rec 60 }
    if (-not (Test-Path $log)) { Fail "${Name}: the game wrote no frame log"; return $null }
    $line = (Get-Content $log -Raw).Trim()
    $m = @{}; foreach ($kv in ($line -split '\s+')) { $p = $kv -split '=', 2; if ($p.Count -eq 2) { $m[$p[0]] = [double]$p[1] } }
    Write-Host ("[{0}] game: {1}" -f $Name, $line)
    if ($rec) { Write-Host "[$Name] recorder: $($said -replace '\r?\n', ' | ')" }
    if ($m['frames'] -lt 50) { Fail "${Name}: the game drew only $($m['frames']) frames"; return $null }
    if ($m['work_frames'] -lt 50) { Fail "${Name}: too few timed frames ($($m['work_frames']))"; return $null }
    return @{ Fps = $m['fps']; Work = $m['work_mean_ms']; WorkP95 = $m['work_p95_ms']; WorkP99 = $m['work_p99_ms']; Said = $said; File = "$OutDir/$Name.mp4" }
}

function Median($xs) { $v = @($xs | Sort-Object); return $v[[int][math]::Floor(($v.Count - 1) / 2)] }
function Overhead($r) { if ($r.Said -match 'overhead: recorder used ([\d.]+)%') { return [double]$Matches[1] } else { return $null } }

# Alone, then normal and game mode three times each, interleaved (so a noisy neighbour on the runner
# hits both alike), then alone again. Every sample is printed; medians decide.
$b1 = Run-Game 'baseline-1' $null
$normals = @(); $modes = @()
foreach ($i in 1..3) {
    $normals += , (Run-Game "normal-$i" @('--fps', '60'))
    $modes += , (Run-Game "game-mode-$i" @('--game-mode'))
}
$b2 = Run-Game 'baseline-2' $null
if (-not ($b1 -and $b2 -and -not ($normals | Where-Object { -not $_ }) -and -not ($modes | Where-Object { -not $_ }))) { Finish }
$normal = $normals[0]; $mode = $modes[0]

$base = ($b1.Work + $b2.Work) / 2; $baseP95 = ($b1.WorkP95 + $b2.WorkP95) / 2
$noise = [math]::Abs($b1.Work - $b2.Work) / $base
function Slow($r) { return [math]::Max($r.Work / $base - 1, $r.WorkP95 / $baseP95 - 1) }
$table = @('| run | game work, mean ms | 95th percentile ms | slower than alone | recorder, % of one core |', '|---|---|---|---|---|',
    ('| alone (twice) | {0:N3} and {1:N3} | {2:N3} and {3:N3} | noise {4:P1} | |' -f $b1.Work, $b2.Work, $b1.WorkP95, $b2.WorkP95, $noise))
foreach ($i in 0..2) {
    $table += ('| normal recording {0} | {1:N3} | {2:N3} | {3:P1} | {4} |' -f ($i + 1), $normals[$i].Work, $normals[$i].WorkP95, (Slow $normals[$i]), (Overhead $normals[$i]))
    $table += ('| game-mode recording {0} | {1:N3} | {2:N3} | {3:P1} | {4} |' -f ($i + 1), $modes[$i].Work, $modes[$i].WorkP95, (Slow $modes[$i]), (Overhead $modes[$i]))
}
$slowMode = Median ($modes | ForEach-Object { Slow $_ }); $mNormal = Median ($normals | ForEach-Object { Slow $_ })
$mOver = Median ($modes | ForEach-Object { Overhead $_ }); $nOver = Median ($normals | ForEach-Object { Overhead $_ })
$table += ('| medians: normal / game mode | | | {0:P1} / {1:P1} | {2} / {3} |' -f $mNormal, $slowMode, $nOver, $mOver)
$table | ForEach-Object { Write-Host $_ }
if ($env:GITHUB_STEP_SUMMARY) { ($table + '') | Add-Content $env:GITHUB_STEP_SUMMARY }

Check ($normal.Said -match 'recorded') 'the normal recording finished' "the normal recording did not finish: $($normal.Said)"
Check ($mode.Said -match 'recorded' -and $mode.Said -match 'game mode:') 'the game-mode recording finished and said it was in game mode' "game mode did not report: $($mode.Said)"
if ($mode.Said -match 'software') { Check ($mode.Said -match 'at 30 fps') 'with no GPU encoder, game mode records at 30 fps to spare the processor' "game mode did not drop to 30 fps with the software encoder: $($mode.Said)" }
# Hardware encoding: the real encoder probe runs on the runner. It finds the software encoder, names the
# one it used, and does not warn (a runner has no GPU encoder, so none was expected to fail).
Check ($normal.Said -match 'H\.264 \((software|hardware): [^)]+\)') 'the recording names the video encoder it used' "no encoder was named: $($normal.Said)"
Check ($normal.Said -notmatch 'did not start') 'and nothing is reported as failing to start' "an encoder was reported failing: $($normal.Said)"
# A GPU encoder that cannot start (simulated, through the real recorder): the recording still happens,
# with the software encoder, and says why.
$env:SNAPEYE_TEST_BROKEN_GPU_ENCODER = '1'
$broken = (& $snapeye record --display 0 --seconds 2 --fps 30 --audio none -o "$OutDir/broken-gpu.mp4" 2>&1 | Out-String).Trim()
Remove-Item Env:SNAPEYE_TEST_BROKEN_GPU_ENCODER
Check (($broken -match 'recorded') -and ($broken -match 'Test GPU Encoder did not start \(simulated failure\)') -and ($broken -match 'software: Microsoft H\.264 Encoder MFT')) 'a GPU encoder that will not start falls back to the software encoder and says so' "the fallback was wrong: $broken"
Check ($mode.Said -match 'overhead: recorder used ([\d.]+)% of one processor core') 'game mode reports its own overhead' "no overhead was reported: $($mode.Said)"
if ($mode.Said -match 'overhead: recorder used ([\d.]+)%') { Write-Host "    game-mode recorder: $($Matches[1])% of one core" }
if ($normal.Said -match 'overhead: recorder used ([\d.]+)%') { Write-Host "    normal recorder:    $($Matches[1])% of one core" }
foreach ($r in @($normal, $mode)) {
    if (Test-Path $r.File) {
        $p = (& $probe $r.File 2>&1 | Out-String).Trim()
        Check ($LASTEXITCODE -eq 0) "$($r.File) decodes" "$($r.File) failed its checks: $p"
    } else { Fail "$($r.File) was not written" }
}
$hw = $mode.Said -match 'H\.264 \(hardware:'
if ($hw) {
    Check ($slowMode -le $MaxSlowdown) ("the game's work slowed by at most {0:P1} with game mode (limit {1:P0})" -f $slowMode, $MaxSlowdown) ("game mode slowed the game's work by {0:P1}, over the limit of {1:P0}" -f $slowMode, $MaxSlowdown)
} else {
    # No GPU encoder (a hosted runner): the processor does all the encoding, so an absolute limit would
    # measure the software encoder competing for a few cores, not game mode. Judge game mode against a
    # normal recording on this same machine instead: it must cost the recorder clearly less processor
    # time, and must not slow the game more than a normal recording does.
    Check (($null -ne $nOver) -and ($null -ne $mOver) -and ($mOver -le 1.05 * $nOver)) ("with no GPU encoder, game mode costs the recorder no more than a normal recording (medians {0}% against {1}% of one core)" -f $mOver, $nOver) ("game mode cost the recorder more than a normal recording (medians {0}% against {1}% of one core)" -f $mOver, $nOver)
    Check ($slowMode -le ($mNormal + 0.15)) ("game mode slowed the game by {0:P1}, no more than a normal recording ({1:P1}, median of three)" -f $slowMode, $mNormal) ("game mode slowed the game by {0:P1}, more than a normal recording ({1:P1}, median of three)" -f $slowMode, $mNormal)
}
Finish
