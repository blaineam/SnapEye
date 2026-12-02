# Moves the second display relative to the primary, so the desktop has
# negative coordinates. Usage: windows-display-position.ps1 -Side left|above|left-offset
param([Parameter(Mandatory = $true)][ValidateSet('left', 'above', 'left-offset')][string]$Side)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'windows-display-lib.ps1')
Write-Host "before:`n$([Modes]::Describe())"
Write-Host ([Modes]::Layout($Side))
Start-Sleep -Seconds 3
Write-Host "after:`n$([Modes]::Describe())"
