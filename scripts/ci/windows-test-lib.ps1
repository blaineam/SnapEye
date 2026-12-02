# Small helpers shared by the CI test scripts. Dot-source it.
Add-Type -AssemblyName System.Drawing

$script:Failures = New-Object System.Collections.ArrayList
function Pass([string]$m) { Write-Host "ok    $m" }
function Fail([string]$m) { Write-Host "FAIL  $m"; [void]$script:Failures.Add($m) }
function Check([bool]$cond, [string]$ok, [string]$bad) { if ($cond) { Pass $ok } else { Fail $bad } }
function Finish { if ($script:Failures.Count -gt 0) { Write-Host "$($script:Failures.Count) check(s) failed"; exit 1 }; Write-Host 'all checks passed'; exit 0 }

# Displays as `snapeye list` prints them: index, name, size, position, scale, primary, hdr.
function Get-Displays([string]$Exe) {
    $out = & $Exe list
    $rx = '^\s+(\d+)\s+(\S+)\s+(\d+)x(\d+) at (-?\d+),(-?\d+)\s+scale (\d+)%(.*)$'
    foreach ($line in $out) {
        if ($line -match $rx) {
            # Copy the groups out first: the -match calls below overwrite $Matches.
            $m = $Matches; $rest = $m[8]
            $nits = 80
            if ($rest -match 'SDR white (\d+) nits') { $nits = [int]$Matches[1] }
            [pscustomobject]@{
                Index = [int]$m[1]; Name = $m[2]; W = [int]$m[3]; H = [int]$m[4]
                X = [int]$m[5]; Y = [int]$m[6]; Scale = [int]$m[7]
                Primary = ($rest -match 'primary'); Hdr = ($rest -match 'HDR'); Nits = $nits
            }
        }
    }
}

# Windows as `snapeye list` prints them.
function Get-Windows([string]$Exe) {
    $rx = '^\s+(\d+)\s+(\*?)\s+(\d+)x(\d+) at (-?\d+),(-?\d+)\s+(.*)$'
    $inWindows = $false
    foreach ($line in (& $Exe list)) {
        if ($line -eq 'Windows:') { $inWindows = $true; continue }
        if ($inWindows -and $line -match $rx) {
            [pscustomobject]@{ Id = [int64]$Matches[1]; Active = ($Matches[2] -eq '*'); W = [int]$Matches[3]; H = [int]$Matches[4]; X = [int]$Matches[5]; Y = [int]$Matches[6]; Title = $Matches[7] }
        }
    }
}

# Starts a long-running command with its output captured; returns an object to wait on.
function Start-Capture([string]$Exe, [string[]]$Arguments, [string]$Name) {
    $dir = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [IO.Path]::GetTempPath() }
    $out = Join-Path $dir "$Name.out"; $err = Join-Path $dir "$Name.err"
    Remove-Item $out, $err -ErrorAction SilentlyContinue
    $p = Start-Process -FilePath $Exe -ArgumentList $Arguments -PassThru -NoNewWindow -RedirectStandardOutput $out -RedirectStandardError $err
    [pscustomobject]@{ Process = $p; Out = $out; Err = $err }
}
function Wait-Capture($c, [int]$Seconds = 20) {
    if (-not $c.Process.WaitForExit($Seconds * 1000)) { Stop-Process -Id $c.Process.Id -Force; return 'TIMEOUT' }
    $text = ''
    if (Test-Path $c.Out) { $text += (Get-Content $c.Out -Raw) }
    if (Test-Path $c.Err) { $text += (Get-Content $c.Err -Raw) }
    return "$text".Trim()
}

function Get-Px([string]$File, [int]$X, [int]$Y) {
    $bmp = [System.Drawing.Bitmap]::new($File)
    try { $c = $bmp.GetPixel($X, $Y); return @($c.R, $c.G, $c.B) } finally { $bmp.Dispose() }
}
function Near([int[]]$Got, [int[]]$Want, [int]$Tol = 6) {
    for ($i = 0; $i -lt 3; $i++) { if ([math]::Abs($Got[$i] - $Want[$i]) -gt $Tol) { return $false } }
    return $true
}
