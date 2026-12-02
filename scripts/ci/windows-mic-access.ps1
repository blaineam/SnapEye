# Lets desktop apps use the microphone, as a user would in Settings > Privacy & security >
# Microphone. CI runner images block it by default, which makes capture fail with "Access is
# denied"; a real user who has turned it off would see the same, and SnapEye says so.
$ErrorActionPreference = 'Stop'
$store = 'SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone'
foreach ($root in 'HKLM:', 'HKCU:') {
    foreach ($key in $store, "$store\NonPackaged") {
        $path = Join-Path $root $key
        New-Item -Path $path -Force | Out-Null
        Set-ItemProperty -Path $path -Name 'Value' -Value 'Allow' -Type String
        Write-Host "$path = $((Get-ItemProperty $path).Value)"
    }
}
# The policy that overrides the per-user choice: 1 = force allow.
$policy = 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\AppPrivacy'
New-Item -Path $policy -Force | Out-Null
Set-ItemProperty -Path $policy -Name 'LetAppsAccessMicrophone' -Value 1 -Type DWord
Write-Host "policy LetAppsAccessMicrophone = $((Get-ItemProperty $policy).LetAppsAccessMicrophone)"
