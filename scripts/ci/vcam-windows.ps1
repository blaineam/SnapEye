# The Media Foundation virtual camera on a Windows runner: register the source DLL, create the
# camera, read it back through SnapEye's own Media Foundation capture path, check the pattern,
# resolution and rate, then the no-signal card, then that stopping leaves nothing behind.
# Needs Windows 11 22H2+ (build 22621); on anything older the probe says so and the script stops.
param([switch]$AllowUnsupported)
$ErrorActionPreference = 'Stop'
$build = [int](Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion').CurrentBuildNumber
$product = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion').ProductName
Write-Host "Windows build $build ($product)"
foreach ($s in 'FrameServer', 'FrameServerMonitor', 'Audiosrv') {
    $svc = Get-Service $s -ErrorAction SilentlyContinue
    Write-Host ("service {0}: {1}" -f $s, $(if ($svc) { "$($svc.Status), start type $($svc.StartType)" } else { 'not present' }))
}
Write-Host ("mfsensorgroup.dll: " + (Test-Path "$env:windir\System32\mfsensorgroup.dll"))
Write-Host ("cameras before: " + ((Get-PnpDevice -Class Camera -ErrorAction SilentlyContinue | ForEach-Object FriendlyName) -join ', '))

try { Start-Service FrameServer -ErrorAction Stop; Write-Host 'FrameServer started' } catch { Write-Host "FrameServer did not start: $_" }
cargo build --locked -p studio-vcam-mf
cargo build --locked -p studio-vcam --bins
cargo build --locked -p studio-vcam --examples
$t = Join-Path $PWD 'target\debug'
$dll = Join-Path $t 'studio_vcam_mf.dll'
if (-not (Test-Path $dll)) { throw "no $dll" }
$out = Join-Path $env:RUNNER_TEMP 'vcam'
New-Item -ItemType Directory -Force -Path $out | Out-Null

function Start-Feed([string[]]$More, [string]$Log) {
    $p = Start-Process -FilePath (Join-Path $t 'vcam-feed.exe') -ArgumentList (@('--windows-dll', $dll) + $More) `
        -RedirectStandardOutput "$Log.out" -RedirectStandardError "$Log.err" -PassThru -NoNewWindow
    for ($i = 0; $i -lt 40; $i++) {
        Start-Sleep -Milliseconds 500
        if ($p.HasExited) { break }
        if ((Get-Content "$Log.out" -ErrorAction SilentlyContinue) -match 'feeding') { break }
    }
    return $p
}

function Show([string]$Log) {
    Get-Content "$Log.out", "$Log.err" -ErrorAction SilentlyContinue | ForEach-Object { Write-Host "    $_" }
}

# --- pattern
$log = Join-Path $out 'feed1'
$feed = Start-Feed @('--seconds', '60', '--width', '1280', '--height', '720', '--fps', '30') $log
Show $log
if ($feed.HasExited) {
    $code = $feed.ExitCode
    if ($code -eq 3 -and $AllowUnsupported) {
        Write-Host "::warning::this runner cannot create a Media Foundation virtual camera; see the log above"
        exit 0
    }
    throw "the feeder exited with $code before feeding (3 = the virtual camera could not start on this Windows)"
}
Start-Sleep -Seconds 3
$list = & (Join-Path $t 'examples\vcam-readback.exe') (Join-Path $out 'p.bgra') 60 2>&1 | Out-String
Write-Host $list
if ($LASTEXITCODE -ne 0) { Stop-Process -Id $feed.Id -Force; throw "reading the camera back failed ($LASTEXITCODE)" }
$m = [regex]::Match($list, 'size (\d+)x(\d+) fps (\d+) measured ([\d.]+)')
if (-not $m.Success) { throw 'no size line from the readback' }
$w = [int]$m.Groups[1].Value; $h = [int]$m.Groups[2].Value; $measured = [double]$m.Groups[4].Value
Write-Host "read back $w x $h at $measured fps"
if ($measured -lt 20 -or $measured -gt 40) { throw "frame rate $measured is not about 30" }
& (Join-Path $t 'vcam-verify.exe') (Join-Path $out 'p.bgra') $w $h pattern --min-frames 60 --distinct-counters 3
if ($LASTEXITCODE -ne 0) { throw 'the pattern read back from the camera is wrong' }
Stop-Process -Id $feed.Id -Force

# --- no signal
Start-Sleep -Seconds 2
$log = Join-Path $out 'feed2'
$feed = Start-Feed @('--seconds', '30', '--silent', '--width', '1280', '--height', '720', '--fps', '30') $log
if ($feed.HasExited) { Show $log; throw 'the silent feeder died' }
Start-Sleep -Seconds 3
& (Join-Path $t 'examples\vcam-readback.exe') (Join-Path $out 'n.bgra') 20
if ($LASTEXITCODE -ne 0) { throw 'reading the no-signal camera failed' }
& (Join-Path $t 'vcam-verify.exe') (Join-Path $out 'n.bgra') $w $h nosignal --min-frames 20
if ($LASTEXITCODE -ne 0) { throw 'the no-signal card was not shown' }
Stop-Process -Id $feed.Id -Force

# --- a clean stop leaves nothing: run a short feed to completion and look
$log = Join-Path $out 'feed3'
$feed = Start-Feed @('--seconds', '6', '--width', '640', '--height', '360', '--fps', '30') $log
$feed.WaitForExit()
Show $log
if ($feed.ExitCode -ne 0) { throw "the short feeder exited with $($feed.ExitCode)" }
if (Test-Path 'HKCU:\Software\Classes\CLSID\{6E7B2D1C-5A0F-4C57-9F2E-5E4B1B6A7D31}') { throw 'the COM registration was left behind' }
$left = & (Join-Path $t 'examples\vcam-readback.exe') (Join-Path $out 'x.bgra') 1 2>&1 | Out-String
if ($LASTEXITCODE -ne 4) { throw "the camera is still listed after stopping: $left" }
if (Test-Path (Join-Path $env:ProgramData 'SnapEye\vcam')) { throw 'the ring folder was left behind' }
Write-Host 'ok'
