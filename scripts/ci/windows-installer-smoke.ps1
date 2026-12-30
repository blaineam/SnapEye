# Runs the single-file installer silently on this machine, checks the per-user install exists, then removes it.
param([Parameter(Mandatory)][string]$Installer)
$ErrorActionPreference = 'Stop'
if (-not (Test-Path $Installer)) { throw "no installer at $Installer" }
$dir = Join-Path $env:LOCALAPPDATA 'Programs\SnapEye'
$p = Start-Process $Installer -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait -PassThru
if ($p.ExitCode -ne 0) { throw "the installer exited with $($p.ExitCode)" }
try {
    $deadline = (Get-Date).AddSeconds(30)
    while (-not (Test-Path (Join-Path $dir 'SnapEye.exe')) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 500 }
    foreach ($f in 'SnapEye.exe', 'snapeye-cli.exe', 'studio_vcam_mf.dll') { if (-not (Test-Path (Join-Path $dir $f))) { throw "the installer did not install $f into $dir" } }
    if (-not (Test-Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\SnapEye')) { throw 'no Settings > Apps entry' }
    & (Join-Path $dir 'snapeye-cli.exe') --version
    if ($LASTEXITCODE -ne 0) { throw 'the installed command-line tool did not run' }
    Write-Host 'installer smoke test passed'
} finally {
    Get-Process SnapEye -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    $exe = Join-Path $dir 'SnapEye.exe'
    if (Test-Path $exe) { & $exe --uninstall --quiet; Start-Sleep 2 }
}
