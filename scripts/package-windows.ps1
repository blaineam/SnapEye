# Packages a release build for one architecture: a portable zip, and an unsigned MSIX for the
# Microsoft Store (the Store signs it). Run after
# `cargo build --release -p snapeye-app -p snapeye-cli -p studio-vcam-mf --target <triple>`.
#   ./scripts/package-windows.ps1 -Arch x64 -OutDir dist
# The Store identity comes from the environment (the values Partner Center shows for the reserved
# name): SNAPEYE_MSIX_IDENTITY_NAME, SNAPEYE_MSIX_PUBLISHER, SNAPEYE_MSIX_PUBLISHER_DISPLAY.
# Without them a clearly marked placeholder identity is used, which is fine for trying the build.
param(
    [Parameter(Mandatory = $true)][ValidateSet('x64', 'arm64')][string]$Arch,
    [string]$OutDir = 'dist'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$triple = @{ x64 = 'x86_64-pc-windows-msvc'; arm64 = 'aarch64-pc-windows-msvc' }[$Arch]
$bin = Join-Path $root "target/$triple/release"
# studio_vcam_mf.dll is the virtual camera's component: SnapEye looks for it next to SnapEye.exe.
$programs = 'SnapEye.exe', 'snapeye-cli.exe', 'studio_vcam_mf.dll'
foreach ($f in $programs) { if (-not (Test-Path (Join-Path $bin $f))) { throw "missing $bin/${f}: build it first" } }

$version = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version = "(\d+\.\d+\.\d+(?:-[0-9A-Za-z.]+)?)"').Matches[0].Groups[1].Value
$msixVersion = ($version -replace '-.*$', '') + '.0'   # the Store reserves the fourth number; a beta suffix is dropped
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path $OutDir).Path

# ---- portable zip
$stage = Join-Path ([IO.Path]::GetTempPath()) "snapeye-zip-$Arch"
Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Path $stage | Out-Null
$programs | ForEach-Object { Copy-Item (Join-Path $bin $_) $stage }
Copy-Item (Join-Path $root 'LICENSE') $stage
Copy-Item (Join-Path $root 'THIRD-PARTY-NOTICES.txt') $stage
@"
SnapEye $version (portable)

Double-click SnapEye.exe. It lives in the notification area (tray) and opens its settings the first
time. Settings are kept in the SnapEyeData folder next to SnapEye.exe, so the folder can be moved.

To install it for your user (Start menu, Settings > Apps, optional start with Windows), run
  SnapEye.exe --install
and to remove it later, use Settings > Apps, or run  SnapEye.exe --uninstall

snapeye-cli.exe is the command-line tool (snapeye-cli --help).
https://github.com/blaineam/SnapEye
"@ | Set-Content (Join-Path $stage 'README.txt') -Encoding UTF8
New-Item -ItemType File -Path (Join-Path $stage 'portable.txt') -Force | Out-Null   # marks it portable
$zip = Join-Path $OutDir "SnapEye-$version-windows-$Arch.zip"
Remove-Item $zip -ErrorAction SilentlyContinue
Compress-Archive -Path (Join-Path $stage '*') -DestinationPath $zip
Write-Host "zip:  $zip"

# ---- MSIX
$makeappx = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\makeappx.exe" -ErrorAction SilentlyContinue |
    Sort-Object { [version]($_.FullName -replace '.*\\bin\\([\d.]+)\\.*', '$1') } | Select-Object -Last 1
if (-not $makeappx) { throw 'makeappx.exe (Windows SDK) not found' }
$identity = if ($env:SNAPEYE_MSIX_IDENTITY_NAME) { $env:SNAPEYE_MSIX_IDENTITY_NAME } else { 'PLACEHOLDER.SnapEye' }
$publisher = if ($env:SNAPEYE_MSIX_PUBLISHER) { $env:SNAPEYE_MSIX_PUBLISHER } else { 'CN=PLACEHOLDER' }
$display = if ($env:SNAPEYE_MSIX_PUBLISHER_DISPLAY) { $env:SNAPEYE_MSIX_PUBLISHER_DISPLAY } else { 'SnapEye (placeholder publisher)' }
$pkg = Join-Path ([IO.Path]::GetTempPath()) "snapeye-msix-$Arch"
Remove-Item $pkg -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Path "$pkg/Assets" | Out-Null
$programs | ForEach-Object { Copy-Item (Join-Path $bin $_) $pkg }
Copy-Item (Join-Path $root 'LICENSE') $pkg
Copy-Item (Join-Path $root 'THIRD-PARTY-NOTICES.txt') $pkg
Copy-Item (Join-Path $root 'packaging/windows/assets/*.png') "$pkg/Assets"
$xml = Get-Content (Join-Path $root 'packaging/windows/AppxManifest.xml.in') -Raw
$xml = $xml.Replace('@IDENTITY_NAME@', $identity).Replace('@PUBLISHER@', [Security.SecurityElement]::Escape($publisher)).Replace('@PUBLISHER_DISPLAY@', [Security.SecurityElement]::Escape($display)).Replace('@VERSION@', $msixVersion).Replace('@ARCH@', $Arch)
Set-Content (Join-Path $pkg 'AppxManifest.xml') $xml -Encoding UTF8
$msix = Join-Path $OutDir "SnapEye-$version-windows-$Arch.msix"
Remove-Item $msix -ErrorAction SilentlyContinue
& $makeappx.FullName pack /d $pkg /p $msix /nv /o
if ($LASTEXITCODE -ne 0) { throw "makeappx failed ($LASTEXITCODE)" }
Write-Host "msix: $msix"
exit 0
