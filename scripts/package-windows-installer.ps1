<#
.SYNOPSIS
  Builds the single-file per-user installer SnapEye-Setup-X.Y.Z.exe with Inno Setup (packaging/windows/installer.iss).
.DESCRIPTION
  The installer only carries the program: it runs the app's own `SnapEye.exe --install`. Needs both release
  builds (x64 and ARM64) in target/<triple>/release. Does not sign: the workflow signs the result with
  scripts/ci/sign-windows.ps1. Requires `iscc` (choco install innosetup).
#>
param([string]$OutDir = 'dist', [string]$Version = '')
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $Version) {
    $Version = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version = "(\d+\.\d+\.\d+(?:-[0-9A-Za-z.]+)?)"').Matches[0].Groups[1].Value
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path $OutDir).Path
$iscc = (Get-Command iscc -ErrorAction SilentlyContinue).Source
if (-not $iscc) { $iscc = Get-ChildItem "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe" -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty FullName }
if (-not $iscc) { throw 'Inno Setup (iscc) not found: choco install innosetup' }
$isccArgs = @("/DAppVersion=$Version", "/DX64Dir=$(Join-Path $root 'target/x86_64-pc-windows-msvc/release')", "/DArm64Dir=$(Join-Path $root 'target/aarch64-pc-windows-msvc/release')", "/DOutDir=$OutDir")
& $iscc @isccArgs (Join-Path $root 'packaging/windows/installer.iss')
if ($LASTEXITCODE -ne 0) { throw "iscc failed ($LASTEXITCODE)" }
$exe = Join-Path $OutDir "SnapEye-Setup-$Version.exe"
if (-not (Test-Path $exe)) { throw "expected $exe" }
Write-Host "installer: $exe (sign it with scripts/ci/sign-windows.ps1)"
