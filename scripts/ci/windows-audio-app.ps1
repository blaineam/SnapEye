# Records one program's sound. Two programs play different tones at the same time; a recording of one
# must contain its tone and none of the other's, whichever program is asked for, by name or by process id.
#   windows-audio-app.ps1 -Dir target/debug [-OutDir shots]
param([Parameter(Mandatory = $true)][string]$Dir, [string]$OutDir = 'shots')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'windows-test-lib.ps1')
$snapeye = Join-Path $Dir 'snapeye-cli.exe'; $probe = Join-Path $Dir 'probe.exe'
$tone = Join-Path $Dir 'tone.exe'
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
# Two copies of the tone player, so they are two different programs by name.
$toneA = Join-Path $Dir 'tone-a.exe'; $toneB = Join-Path $Dir 'tone-b.exe'
Copy-Item $tone $toneA -Force; Copy-Item $tone $toneB -Force

function Start-Tones() {
    $a = Start-Process $toneA -ArgumentList '440', '30' -PassThru -NoNewWindow
    $b = Start-Process $toneB -ArgumentList '880', '30' -PassThru -NoNewWindow
    Start-Sleep -Seconds 2
    return @($a, $b)
}
function Stop-Tones($procs) { foreach ($p in $procs) { if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force } } }

# Record 5 s of the given --audio-app and probe it: wanted tone present, the other absent.
function Case([string]$Name, [string]$App, [double]$Want, [double]$Other, $procs) {
    $file = "$OutDir/$Name.mp4"
    Remove-Item $file -ErrorAction SilentlyContinue
    $env:SNAPEYE_TRACE = '1'
    $c = Start-Capture $snapeye @('record', '--display', '0', '--fps', '30', '--no-cursor', '--seconds', '5', '--audio-app', $App, '-o', $file) "app-$Name"
    $said = Wait-Capture $c 60
    Write-Host "[$Name] exit code $($c.Process.ExitCode): $($said -replace '\r?\n', ' | ')"
    Check (($c.Process.ExitCode -eq 0) -and ($said -match 'audio: 1 track \(application\)')) "${Name}: recorded one application track" "${Name}: recording failed: $said"
    if (-not (Test-Path $file)) { Fail "${Name}: no file was written"; return }
    $p = (& $probe $file '--fps' '30' '--audio-streams' '1' '--tone' "$Want" '--no-tone' "$Other" 2>&1 | Out-String).Trim()
    $p -split "`r?`n" | ForEach-Object { Write-Host "    $_" }
    Check ($LASTEXITCODE -eq 0) "${Name}: only the $Want Hz program is in the recording" "${Name}: the recording is not just the $Want Hz program"
}

$procs = Start-Tones
try {
    $list = (& $snapeye audio-apps 2>&1 | Out-String)
    Write-Host '--- audio-apps'; Write-Host $list
    Check (($list -match 'tone-a') -and ($list -match 'tone-b')) 'audio-apps lists both programs' 'audio-apps does not list the two tone programs'
    Case 'first-by-name' 'tone-a' 440 880 $procs
    Case 'second-by-name' 'tone-b.exe' 880 440 $procs
    Case 'first-by-pid' "$($procs[0].Id)" 440 880 $procs
    Case 'second-by-pid' "$($procs[1].Id)" 880 440 $procs
    # A program that is not running is refused with a reason (never silently recording everything).
    $bad = (& $snapeye record --display 0 --seconds 2 --audio-app 'no-such-program' -o "$OutDir/bad.mp4" 2>&1 | Out-String)
    Check (($LASTEXITCODE -ne 0) -and ($bad -match 'no running program')) 'an unknown program is refused with a reason' "an unknown program was not refused clearly: $bad"
    $badPid = (& $snapeye record --display 0 --seconds 2 --audio-app '999999' -o "$OutDir/bad2.mp4" 2>&1 | Out-String)
    Check (($LASTEXITCODE -ne 0) -and ($badPid -match 'process id')) 'an unknown process id is refused with a reason' "an unknown process id was not refused clearly: $badPid"
} finally {
    Stop-Tones $procs
}
Finish
