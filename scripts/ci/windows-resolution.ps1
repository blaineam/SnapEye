# Lists the display modes Windows offers and switches to the requested one
# (or the closest at least that large, else the largest available).
#   windows-resolution.ps1 -Width 1920 -Height 1080
param([int]$Width = 0, [int]$Height = 0)
$ErrorActionPreference = 'Stop'

. (Join-Path $PSScriptRoot 'windows-display-lib.ps1')

Write-Host "current:   $([Modes]::Current())"
Write-Host "available: $([Modes]::Available() -join ', ')"
if ($Width -gt 0) {
    Write-Host "switching: $([Modes]::Set($Width, $Height))"
    Start-Sleep -Seconds 3
    Write-Host "now:       $([Modes]::Current())"
}
