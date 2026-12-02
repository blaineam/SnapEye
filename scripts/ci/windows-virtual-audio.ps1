# Adds a virtual speaker and microphone to a CI runner (Virtual Audio Driver, MIT), since hosted
# runners have no sound hardware. Both downloads are pinned to a SHA-256 and the script stops on
# any mismatch. Needs an elevated, disposable machine: it trusts the driver's signing certificate.
$ErrorActionPreference = 'Stop'

$downloads = @(
    @{ Name = 'nefcon.zip'; Url = 'https://github.com/nefarius/nefcon/releases/download/v1.14.0/nefcon_v1.14.0.zip';
       Sha = 'A15557DA24A9EFCA203158DE3B43B0EAF982DB231F0194031F1ED428BC13E669' },
    @{ Name = 'audio.zip'; Url = 'https://github.com/VirtualDrivers/Virtual-Display-Driver/releases/download/25.7.23/VirtualAudioDriver-x86.Driver.Only.zip';
       Sha = 'AD5C773DEABE850FAF89BAFB4A62DED266FE6069AA07FC6F61C154E7FCB1A825' }
)
$work = Join-Path $env:RUNNER_TEMP 'vad'
New-Item -ItemType Directory -Force -Path $work | Out-Null
foreach ($d in $downloads) {
    $path = Join-Path $work $d.Name
    Invoke-WebRequest -Uri $d.Url -OutFile $path -UseBasicParsing
    $hash = (Get-FileHash $path -Algorithm SHA256).Hash
    if ($hash -ne $d.Sha) { throw "$($d.Name): SHA-256 is $hash, expected $($d.Sha). Refusing to continue." }
    Write-Host "verified $($d.Name) $hash"
    Expand-Archive -Path $path -DestinationPath (Join-Path $work ($d.Name -replace '\.zip$', '')) -Force
}
Write-Host 'driver package contents:'
Get-ChildItem (Join-Path $work 'audio') -Recurse | ForEach-Object { Write-Host "  $($_.FullName.Substring($work.Length))  ($($_.Length) bytes)" }

$inf = Get-ChildItem (Join-Path $work 'audio') -Recurse -Filter '*.inf' | Select-Object -First 1
$cat = Get-ChildItem (Join-Path $work 'audio') -Recurse -Filter '*.cat' | Select-Object -First 1
if (-not $inf -or -not $cat) { throw 'the driver package has no .inf or .cat' }
$hwid = ([regex]::Match((Get-Content $inf.FullName -Raw), 'ROOT\\[A-Za-z0-9_]+', 'IgnoreCase')).Value
if (-not $hwid) { $hwid = 'ROOT\VirtualAudioDriver' }
Write-Host "inf: $($inf.Name), hardware id: $hwid"

# Trust the certificates the package is signed with.
$certs = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2Collection
$certs.Import([System.IO.File]::ReadAllBytes($cat.FullName))
foreach ($c in $certs) {
    $f = Join-Path $work "$($c.Thumbprint).cer"
    [System.IO.File]::WriteAllBytes($f, $c.Export([System.Security.Cryptography.X509Certificates.X509ContentType]::Cert))
    Import-Certificate -FilePath $f -CertStoreLocation 'Cert:\LocalMachine\TrustedPublisher' | Out-Null
}

$install = Start-Process -FilePath (Join-Path $work 'nefcon\x64\nefconw.exe') -Wait -PassThru -WorkingDirectory $inf.DirectoryName `
    -ArgumentList 'install', $inf.Name, $hwid
Write-Host "nefconw exit code: $($install.ExitCode)"

foreach ($svc in 'AudioEndpointBuilder', 'Audiosrv') {
    try { Set-Service $svc -StartupType Automatic; Start-Service $svc } catch { Write-Host "service ${svc}: $_" }
}
for ($i = 0; $i -lt 60; $i++) {
    $ends = @(Get-PnpDevice -Class AudioEndpoint -Status OK -ErrorAction SilentlyContinue)
    if ($ends.Count -ge 2) { break }
    Start-Sleep -Seconds 1
}
Write-Host 'audio endpoints:'
Get-PnpDevice -Class AudioEndpoint -ErrorAction SilentlyContinue | ForEach-Object { Write-Host "  $($_.FriendlyName)  [$($_.Status)]" }
if (@(Get-PnpDevice -Class AudioEndpoint -Status OK -ErrorAction SilentlyContinue).Count -lt 1) { throw 'no audio endpoint appeared' }
