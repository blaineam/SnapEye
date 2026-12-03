# VR per-eye capture, tested against a fake openvr_api.dll that serves a known moving picture
# per eye (crates/snapeye-fake-openvr). No headset needed. Proves: the DLL is found and loaded,
# SteamVR-missing and headset-missing give friendly errors, each eye's screenshot and recording
# equal that eye's pattern (and not the other's), frame rate, and the eye choice never mixes up.
param(
    [Parameter(Mandatory)][string]$Exe,       # snapeye-cli.exe
    [Parameter(Mandatory)][string]$Fake,      # the fake openvr_api.dll
    [Parameter(Mandatory)][string]$Vrprobe,
    [Parameter(Mandatory)][string]$Probe
)
. "$PSScriptRoot/windows-test-lib.ps1"
$ErrorActionPreference = 'Stop'

$work = Join-Path ($(if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [IO.Path]::GetTempPath() })) 'vr-test'
Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory $work | Out-Null

# Run a command with extra environment variables, wait, give back exit code and all its output.
function Run([string]$Command, [string[]]$CommandArgs, [hashtable]$Vars = @{}, [int]$Seconds = 60) {
    $saved = @{}
    foreach ($k in $Vars.Keys) { $saved[$k] = [Environment]::GetEnvironmentVariable($k); [Environment]::SetEnvironmentVariable($k, $Vars[$k]) }
    try {
        $c = Start-Capture $Command $CommandArgs ('vr-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
        $text = Wait-Capture $c $Seconds
        return [pscustomobject]@{ Code = $(if ($text -eq 'TIMEOUT') { -1 } else { $c.Process.ExitCode }); Text = $text }
    } finally {
        foreach ($k in $saved.Keys) { [Environment]::SetEnvironmentVariable($k, $saved[$k]) }
    }
}

$fakeEnv = @{ SNAPEYE_OPENVR_DLL = $Fake }

# ---- 1. no runtime at all: a copy of the app with no openvr_api.dll next to it
$lonely = Join-Path $work 'lonely'
New-Item -ItemType Directory $lonely | Out-Null
Copy-Item $Exe (Join-Path $lonely 'snapeye.exe')
$bare = Join-Path $lonely 'snapeye.exe'
$r = Run $bare @('shot', '--vr', 'left', '-o', (Join-Path $work 'none.png')) @{ SNAPEYE_OPENVR_DLL = '' }
Check ($r.Code -ne 0) 'with no SteamVR runtime the shot fails' "the shot succeeded without a runtime: $($r.Text)"
Check ($r.Text -match 'openvr_api\.dll' -and $r.Text -match 'SteamVR') 'the error names openvr_api.dll and SteamVR' "the error is not friendly: $($r.Text)"
Check ($r.Text -notmatch 'panicked|0x[0-9A-F]{8}') 'the error is plain words, not a crash' "the error looks like a crash: $($r.Text)"
Check (-not (Test-Path (Join-Path $work 'none.png'))) 'no picture was written' 'a picture was written anyway'
$r = Run $bare @('record', '--vr', 'left', '--seconds', '1', '--audio', 'none', '-o', (Join-Path $work 'none.mp4')) @{ SNAPEYE_OPENVR_DLL = '' }
Check ($r.Code -ne 0 -and $r.Text -match 'SteamVR') 'with no SteamVR runtime the recording fails with the same plain error' "recording without a runtime: code $($r.Code), $($r.Text)"
$r = Run $bare @('doctor') @{ SNAPEYE_OPENVR_DLL = '' }
Check ($r.Text -match 'VR headset\s+yes' -and $r.Text -match 'VR now:.*openvr_api') 'doctor says why VR is unavailable' "doctor: $($r.Text)"

# ---- 2. runtime present but SteamVR not running / no headset
$r = Run $Exe @('shot', '--vr', 'right', '-o', (Join-Path $work 'x.png')) ($fakeEnv + @{ FAKE_OPENVR_MODE = 'no-steamvr' })
Check ($r.Code -ne 0 -and $r.Text -match "SteamVR isn't running") 'SteamVR not running gives its own plain error' "not-running: code $($r.Code), $($r.Text)"
$r = Run $Exe @('shot', '--vr', 'right', '-o', (Join-Path $work 'x.png')) ($fakeEnv + @{ FAKE_OPENVR_MODE = 'no-hmd' })
Check ($r.Code -ne 0 -and $r.Text -match 'no headset') 'no headset gives its own plain error' "no-headset: code $($r.Code), $($r.Text)"

# ---- 3. a healthy runtime
$r = Run $Exe @('doctor') $fakeEnv
Check ($r.Text -match 'VR now:\s+ready \(SnapEye Fake Headset\)') 'doctor sees the headset' "doctor: $($r.Text)"

# ---- 4. screenshots, each eye, compared pixel for pixel
foreach ($eye in 'left', 'right') {
    $other = if ($eye -eq 'left') { 'right' } else { 'left' }
    $png = Join-Path $work "$eye.png"
    $r = Run $Exe @('shot', '--vr', $eye, '-o', $png) $fakeEnv
    Check ($r.Code -eq 0 -and (Test-Path $png)) "$eye eye screenshot taken" "$eye eye screenshot failed: $($r.Text)"
    if (Test-Path $png) {
        $v = Run $Vrprobe @('--png', $png, '--eye', $eye)
        Write-Host $v.Text
        Check ($v.Code -eq 0) "the $eye eye's screenshot equals the $eye eye's pattern" "the $eye eye's screenshot is wrong"
        $v = Run $Vrprobe @('--png', $png, '--eye', $other)
        Check ($v.Code -ne 0) "the $eye eye's screenshot is rejected as the $other eye (the checker can tell them apart)" "the checker accepted the $eye eye as the $other eye"
    }
}
# both eyes in one go: two files, never overwriting each other
$both = Join-Path $work 'both.png'
$r = Run $Exe @('shot', '--vr', 'both', '-o', $both) $fakeEnv
Check ($r.Code -eq 0) 'both eyes screenshot taken' "both-eyes screenshot failed: $($r.Text)"
foreach ($eye in 'left', 'right') {
    $f = Join-Path $work "both-$eye-eye.png"
    Check (Test-Path $f) "both: the $eye eye got its own file" "both: $f is missing"
    if (Test-Path $f) {
        $v = Run $Vrprobe @('--png', $f, '--eye', $eye)
        Check ($v.Code -eq 0) "both: the file named $eye holds the $eye eye" "both: the file named $eye does not hold the $eye eye: $($v.Text)"
    }
}
# sRGB textures (what a real mirror often is) come out the same, within rounding
$srgb = Join-Path $work 'srgb-left.png'
$r = Run $Exe @('shot', '--vr', 'left', '-o', $srgb) ($fakeEnv + @{ FAKE_OPENVR_FORMAT = 'srgb' })
$v = Run $Vrprobe @('--png', $srgb, '--eye', 'left', '--max-error', '1.5')
Check ($r.Code -eq 0 -and $v.Code -eq 0) 'an sRGB mirror texture gives the same colours' "sRGB: $($r.Text) $($v.Text)"

# ---- 5. recordings: pattern, size, frame rate
foreach ($eye in 'left', 'right') {
    $mp4 = Join-Path $work "$eye.mp4"
    $r = Run $Exe @('record', '--vr', $eye, '--seconds', '3', '--fps', '30', '--audio', 'none', '--software', '-o', $mp4) $fakeEnv 90
    Check ($r.Code -eq 0 -and (Test-Path $mp4)) "$eye eye recorded" "$eye eye recording failed: $($r.Text)"
    if (Test-Path $mp4) {
        $p = Run $Probe @($mp4, '--fps', '30', '--seconds', '3', '--size', '576x648')
        Write-Host $p.Text
        Check ($p.Code -eq 0) "the $eye eye's recording is 576x648 at 30 fps for 3 seconds" "the $eye eye's recording has the wrong shape: $($p.Text)"
        $v = Run $Vrprobe @('--video', $mp4, '--eye', $eye)
        Write-Host $v.Text
        Check ($v.Code -eq 0) "the $eye eye's recording shows the $eye eye's moving pattern" "the $eye eye's recording is wrong"
        $other = if ($eye -eq 'left') { 'right' } else { 'left' }
        $v = Run $Vrprobe @('--video', $mp4, '--eye', $other)
        Check ($v.Code -ne 0) "the $eye eye's recording is rejected as the $other eye" "the checker accepted the $eye eye's recording as the $other eye"
    }
}
$bothMp4 = Join-Path $work 'both.mp4'
$r = Run $Exe @('record', '--vr', 'both', '--seconds', '2', '--fps', '30', '--audio', 'none', '--software', '-o', $bothMp4) $fakeEnv 90
Check ($r.Code -eq 0) 'both eyes recorded together' "both-eyes recording failed: $($r.Text)"
foreach ($eye in 'left', 'right') {
    $f = Join-Path $work "both-$eye-eye.mp4"
    Check (Test-Path $f) "both: the $eye eye got its own video" "both: $f is missing"
    if (Test-Path $f) {
        $v = Run $Vrprobe @('--video', $f, '--eye', $eye)
        Check ($v.Code -eq 0) "both: the video named $eye holds the $eye eye" "both: the video named $eye does not hold the $eye eye: $($v.Text)"
    }
}

# keep the evidence for the artifact upload
$keep = Join-Path $PWD 'vr-shots'
New-Item -ItemType Directory $keep -Force | Out-Null
Get-ChildItem $work -Include *.png, *.mp4 -Recurse | Copy-Item -Destination $keep -ErrorAction SilentlyContinue
Finish
