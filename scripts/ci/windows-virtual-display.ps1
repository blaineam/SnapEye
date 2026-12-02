# Adds a virtual monitor to a CI runner (Virtual Display Driver, MIT) so multi-monitor
# behaviour can be tested without hardware. Both downloads are pinned to a SHA-256
# and the script stops on any mismatch. Needs an elevated, disposable machine: it
# trusts the driver's signing certificate in the machine's TrustedPublisher store.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'windows-display-lib.ps1')

$downloads = @(
    @{ Name = 'nefcon.zip'; Url = 'https://github.com/nefarius/nefcon/releases/download/v1.14.0/nefcon_v1.14.0.zip';
       Sha = 'A15557DA24A9EFCA203158DE3B43B0EAF982DB231F0194031F1ED428BC13E669' },
    @{ Name = 'driver.zip'; Url = 'https://github.com/VirtualDrivers/Virtual-Display-Driver/releases/download/25.7.23/VirtualDisplayDriver-x86.Driver.Only.zip';
       Sha = 'E24210692B442B39AF763536330CE78B423F19342B7A7792C26DE3944E418B3A' }
)
$work = Join-Path $env:RUNNER_TEMP 'vdd'
New-Item -ItemType Directory -Force -Path $work | Out-Null
foreach ($d in $downloads) {
    $path = Join-Path $work $d.Name
    Invoke-WebRequest -Uri $d.Url -OutFile $path -UseBasicParsing
    $hash = (Get-FileHash $path -Algorithm SHA256).Hash
    if ($hash -ne $d.Sha) { throw "$($d.Name): SHA-256 is $hash, expected $($d.Sha). Refusing to continue." }
    Write-Host "verified $($d.Name) $hash"
    Expand-Archive -Path $path -DestinationPath $work -Force
}

# Trust the certificates the driver package is signed with.
$cat = Join-Path $work 'VirtualDisplayDriver\mttvdd.cat'
$certs = New-Object System.Security.Cryptography.X509Certificates.X509Certificate2Collection
$certs.Import([System.IO.File]::ReadAllBytes($cat))
foreach ($c in $certs) {
    $f = Join-Path $work "$($c.Thumbprint).cer"
    [System.IO.File]::WriteAllBytes($f, $c.Export([System.Security.Cryptography.X509Certificates.X509ContentType]::Cert))
    Import-Certificate -FilePath $f -CertStoreLocation 'Cert:\LocalMachine\TrustedPublisher' | Out-Null
}

$before = [Modes]::Count()
# nefconw is a windowless program: calling it directly returns before it finishes,
# so start it and wait. Its exit code is advisory; what counts is the display appearing.
$install = Start-Process -FilePath (Join-Path $work 'x64\nefconw.exe') -Wait -PassThru -WorkingDirectory $work `
    -ArgumentList 'install', '.\VirtualDisplayDriver\MttVDD.inf', 'Root\MttVDD'
Write-Host "nefconw exit code: $($install.ExitCode)"

for ($i = 0; $i -lt 60 -and [Modes]::Count() -le $before; $i++) { Start-Sleep -Seconds 1 }
Write-Host "displays now:`n$([Modes]::Describe())"
if ([Modes]::Count() -le $before) { throw 'the virtual display never appeared' }
