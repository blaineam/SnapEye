# Parses every CI script with PowerShell's own parser, so syntax slips fail fast on a cheap job.
$bad = 0
foreach ($f in Get-ChildItem scripts/ci/*.ps1) {
    $errs = $null; $tokens = $null
    [void][System.Management.Automation.Language.Parser]::ParseFile($f.FullName, [ref]$tokens, [ref]$errs)
    if ($errs.Count -gt 0) { $bad++; foreach ($e in $errs) { Write-Host "$($f.Name):$($e.Extent.StartLineNumber): $($e.Message)" } } else { Write-Host "ok  $($f.Name)" }
}
exit $bad
