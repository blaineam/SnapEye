# Arranges the two displays in one step. Each -Vdd / -Hv spec is "WIDTHxHEIGHT@X,Y" and may end
# in ",primary". Example:
#   windows-display-config.ps1 -Vdd "3840x2160@0,0,primary" -Hv "1920x1080@3840,0"
param([string]$Vdd = '', [string]$Hv = '')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'windows-display-lib.ps1')

function Stage($role, $spec) {
    if (-not $spec) { return }
    if ($spec -notmatch '^(\d+)x(\d+)@(-?\d+),(-?\d+)(,primary)?$') { throw "bad spec '$spec'" }
    Write-Host ([Modes]::Configure($role, [int]$Matches[1], [int]$Matches[2], [int]$Matches[3], [int]$Matches[4], [bool]$Matches[5]))
}
Write-Host "before:`n$([Modes]::Describe())"
# The primary must be staged first so the other display can be placed relative to it.
if ($Vdd -match 'primary') { Stage 'vdd' $Vdd; Stage 'hv' $Hv } else { Stage 'hv' $Hv; Stage 'vdd' $Vdd }
Write-Host ([Modes]::Commit())
Start-Sleep -Seconds 4
Write-Host "after:`n$([Modes]::Describe())"
