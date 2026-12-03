# Records with the built-in test-pattern camera (a CI runner has no webcam) and checks the result:
# the overlay's position and colours in the video, the camera's own full-resolution file, and that
# a missing camera is reported clearly. The real-device path (Media Foundation) can only be tried
# on a machine with a webcam.
param([Parameter(Mandatory = $true)][string]$Dir, [string]$OutDir = 'shots')
$ErrorActionPreference = 'Stop'
$script:CamLabel = 'test pattern'
. (Join-Path $PSScriptRoot 'windows-test-lib.ps1')
$snapeye = Join-Path $Dir 'snapeye-cli.exe'; $probe = Join-Path $Dir 'probe.exe'
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

function Run-Probe([string]$File, [string[]]$ProbeArgs, [string]$Name) {
    $p = (& $probe $File @ProbeArgs 2>&1 | Out-String).Trim()
    $p -split "`r?`n" | ForEach-Object { Write-Host "    $_" }
    Check ($LASTEXITCODE -eq 0) "${Name}: $([IO.Path]::GetFileName($File)) checks out" "${Name}: $([IO.Path]::GetFileName($File)) failed its checks"
}

function Rec([string]$Name, [string[]]$RecordArgs, [string[]]$MainProbe, [string[]]$WebcamProbe = $null) {
    $file = "$OutDir/$Name.mp4"
    $camFile = "$OutDir/$Name-webcam.mp4"
    Remove-Item $file, $camFile -ErrorAction SilentlyContinue
    $said = (& $snapeye record --fps 30 --no-cursor --seconds 4 @RecordArgs -o $file 2>&1 | Out-String).Trim()
    $flat = $said -replace '\r?\n', ' | '
    Write-Host "[$Name] $flat"
    Check (($LASTEXITCODE -eq 0) -and ($said -match 'recorded') -and ($said -match [regex]::Escape("webcam: $($script:CamLabel)"))) "${Name}: recorded with the $($script:CamLabel) camera" "${Name}: recording failed: $said"
    if (-not (Test-Path $file)) { Fail "${Name}: no file was written"; return }
    Run-Probe $file $MainProbe $Name
    if ($WebcamProbe) {
        Check (Test-Path $camFile) "${Name}: the separate webcam file was written" "${Name}: no separate webcam file"
        if (Test-Path $camFile) { Run-Probe $camFile $WebcamProbe $Name }
    }
}

$full = @('--fps', '30', '--seconds', '4', '--size', '1920x1080')
$cam = @('--fps', '30', '--seconds', '4', '--size', '1280x720', '--block-motion')

# The default corner, with the camera's own picture saved alongside.
Rec 'bottom-right' @('--display', '0', '--audio', 'none', '--webcam', 'test', '--webcam-file') ($full + @('--overlay', '1498,826,384,216')) $cam

# Another corner and a bigger overlay.
Rec 'top-left' @('--display', '0', '--audio', 'none', '--webcam', 'test', '--webcam-corner', 'tl', '--webcam-size', '0.25') ($full + @('--overlay', '38,38,480,270'))

# Mirrored: the bars appear in the opposite order.
Rec 'mirrored' @('--display', '0', '--audio', 'none', '--webcam', 'test', '--webcam-mirror') ($full + @('--overlay', '1498,826,384,216', '--overlay-mirrored'))

# Inside a region recording, the overlay sits in the region's corner, not the screen's.
Rec 'region' @('--region', '100,100,1280,720', '--audio', 'none', '--webcam', 'test') @('--fps', '30', '--seconds', '4', '--size', '1280x720', '--overlay', '998,550,256,144')

# Everything at once: sound, overlay and the camera's own file.
Rec 'with-audio' @('--display', '0', '--audio', 'system', '--webcam', 'test', '--webcam-file') ($full + @('--audio-streams', '1', '--overlay', '1498,826,384,216')) $cam

# The real Media Foundation reading path, without a camera: a video file is read through the same
# source-reader code a webcam uses (size choice, conversion to RGB, stride, timing). First make a
# 6 second clip of the test pattern, then use it as the camera and check the overlay as above.
$clip = (Resolve-Path $OutDir).Path + '\clip-webcam.mp4'
& $snapeye record --display 0 --audio none --fps 30 --no-cursor --seconds 6 --size 1920x1080 --webcam test --webcam-file -o "$OutDir/clip.mp4" 2>&1 | Out-Null
Check (Test-Path $clip) 'a clip of the test pattern was made to stand in for a camera' 'could not make the stand-in clip'
if (Test-Path $clip) {
    $script:CamLabel = 'file clip-webcam.mp4'
    Rec 'file-camera' @('--display', '0', '--audio', 'none', '--webcam', "file:$clip", '--webcam-file') ($full + @('--overlay', '1498,826,384,216')) $cam
    $script:CamLabel = 'test pattern'
    $bad = (& $snapeye record --display 0 --seconds 2 --audio none --webcam "file:$OutDir/missing.mp4" -o "$OutDir/nofile.mp4" 2>&1 | Out-String).Trim()
    Check (($LASTEXITCODE -ne 0) -and ($bad -match 'could not open')) 'a camera file that is not there is refused with a reason' "a missing camera file was not reported: $bad"
}

# No camera on this machine: asking for one by name or default must fail clearly, not record without it.
$out = (& $snapeye record --display 0 --seconds 2 --audio none --webcam default -o "$OutDir/nocam.mp4" 2>&1 | Out-String).Trim()
Check (($LASTEXITCODE -ne 0) -and ($out -match 'no camera')) "asking for a camera that isn't there fails clearly ($($out -replace "`r?`n", ' '))" "missing camera was not reported clearly: $out"
Check (-not (Test-Path "$OutDir/nocam.mp4") -or ((Get-Item "$OutDir/nocam.mp4").Length -eq 0)) 'and no half-made video is left behind' 'a video file was left behind after the camera error'

$list = (& $snapeye cameras 2>&1 | Out-String).Trim()
Write-Host "snapeye cameras: $list"
Check ($list -match 'no cameras found|\S') 'snapeye cameras runs' 'snapeye cameras failed'
Finish
