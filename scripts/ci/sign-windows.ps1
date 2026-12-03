# Authenticode-sign the given files when SNAPEYE_SIGN_PFX_BASE64 (+ SNAPEYE_SIGN_PFX_PASSWORD) are set; otherwise
# say so and leave them unsigned (SmartScreen will warn). Usage: sign-windows.ps1 file1.exe file2.exe
param([Parameter(ValueFromRemainingArguments = $true)][string[]]$Files)
$ErrorActionPreference = 'Stop'
if (-not $env:SNAPEYE_SIGN_PFX_BASE64) { Write-Host '::notice title=Unsigned::no Windows code signing certificate is configured'; exit 0 }
$signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" | Sort-Object { [version]($_.FullName -replace '.*\\bin\\([\d.]+)\\.*', '$1') } | Select-Object -Last 1
$pfx = Join-Path ([IO.Path]::GetTempPath()) 'snapeye-sign.pfx'
[IO.File]::WriteAllBytes($pfx, [Convert]::FromBase64String($env:SNAPEYE_SIGN_PFX_BASE64))
try {
    foreach ($f in $Files) {
        & $signtool.FullName sign /f $pfx /p $env:SNAPEYE_SIGN_PFX_PASSWORD /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 $f
        if ($LASTEXITCODE -ne 0) { throw "signtool failed for $f" }
        & $signtool.FullName verify /pa $f
        if ($LASTEXITCODE -ne 0) { throw "signature check failed for $f" }
    }
} finally { Remove-Item $pfx -Force -ErrorAction SilentlyContinue }
