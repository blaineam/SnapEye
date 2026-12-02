# Runs the real tray app and checks it does what an invisible tray app should: no window when idle,
# the shortcut opens the toolbar, a capture is saved and previewed, recording starts and stops from
# the shortcut, a second launch doesn't start a second copy, and it installs and uninstalls cleanly.
param([Parameter(Mandatory = $true)][string]$Dir, [string]$OutDir = 'shots')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'windows-test-lib.ps1')
$app = Join-Path $Dir 'SnapEye.exe'; $cli = Join-Path $Dir 'snapeye-cli.exe'
$synth = Join-Path $Dir 'synth.exe'; $probe = Join-Path $Dir 'probe.exe'
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$desktop = [Environment]::GetFolderPath('Desktop')
$data = Join-Path $env:RUNNER_TEMP 'snapeye-data'
Remove-Item $data -Recurse -Force -ErrorAction SilentlyContinue
$env:SNAPEYE_DATA_DIR = $data      # settings live here, not in the runner profile
$env:SNAPEYE_NO_DIALOG = '1'       # no message boxes

Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class Win {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowW(string cls, string title);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint msg, IntPtr w, IntPtr l);
}
'@
# A visible top-level window with exactly this title, or 0.
function Find([string]$title) { $h = [Win]::FindWindowW($null, $title); if ($h -ne [IntPtr]::Zero -and [Win]::IsWindowVisible($h)) { return $h } return [IntPtr]::Zero }
function Wait-Window([string]$title, [int]$seconds = 30) {
    for ($i = 0; $i -lt $seconds * 4; $i++) { $h = Find $title; if ($h -ne [IntPtr]::Zero) { return $h }; Start-Sleep -Milliseconds 250 }
    return [IntPtr]::Zero
}
function Wait-NoWindow([string]$title, [int]$seconds = 15) {
    for ($i = 0; $i -lt $seconds * 4; $i++) { if ((Find $title) -eq [IntPtr]::Zero) { return $true }; Start-Sleep -Milliseconds 250 }
    return $false
}
function Close-Window([IntPtr]$h) { [void][Win]::PostMessageW($h, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) }   # WM_CLOSE
function Snap([IntPtr]$h, [string]$name) { & $cli shot --window ([int64]$h) -o "$OutDir/$name.png" 2>&1 | Out-Null }
function Running { @(Get-Process -Name SnapEye -ErrorAction SilentlyContinue) }

$ready = Join-Path $env:RUNNER_TEMP 'app-pick.ready'
$env:SNAPEYE_PICK_READY_FILE = $ready

# ---- first run: the settings window explains where SnapEye lives
$p = Start-Process $app -PassThru
$settings = Wait-Window 'SnapEye Settings' 60
Check ($settings -ne [IntPtr]::Zero) 'first run opens the settings window' 'the settings window never appeared (does this machine have WebView2?)'
if ($settings -eq [IntPtr]::Zero) { Get-Process SnapEye -ErrorAction SilentlyContinue | Out-String | Write-Host; Get-Content (Join-Path $data 'app.log') -ErrorAction SilentlyContinue | Write-Host; Finish }
Start-Sleep -Seconds 2
Snap $settings 'app-settings'
Check (Test-Path (Join-Path $data 'settings.json')) 'settings were saved to the data folder' 'no settings.json was written'
$json = Get-Content (Join-Path $data 'settings.json') -Raw | ConvertFrom-Json
Check ($json.hotkeys.region -eq 'Ctrl+Shift+4') "shortcuts are stored as plain text ($($json.hotkeys.region))" "shortcut stored as: $($json.hotkeys.region)"

# ---- closing it leaves SnapEye running with no window at all
Close-Window $settings
Check (Wait-NoWindow 'SnapEye Settings') 'closing the settings window leaves nothing on screen' 'the settings window did not close'
Start-Sleep -Seconds 1
Check ((Running).Count -ge 1 -and -not $p.HasExited) 'and the app keeps running (it lives in the tray)' 'the app quit when its window closed'
Check (@('SnapEye Toolbar', 'SnapEye Settings', 'SnapEye') | ForEach-Object { (Find $_) -eq [IntPtr]::Zero } | Where-Object { -not $_ } | Measure-Object | ForEach-Object { $_.Count -eq 0 }) 'idle: no SnapEye window of any kind is showing' 'idle, a SnapEye window is still showing'

# ---- the toolbar
& $synth key ctrl+shift+5
$bar = Wait-Window 'SnapEye Toolbar' 20
Check ($bar -ne [IntPtr]::Zero) 'Ctrl+Shift+5 opens the toolbar' 'the toolbar did not open'
if ($bar -ne [IntPtr]::Zero) {
    Start-Sleep -Seconds 2
    Snap $bar 'app-toolbar'
    & $synth key esc
    Check (Wait-NoWindow 'SnapEye Toolbar') 'Esc closes the toolbar' 'Esc did not close the toolbar'
}

# ---- an instant screenshot: saved to the Desktop, and a preview appears
Get-ChildItem $desktop -Filter 'SnapEye *' -ErrorAction SilentlyContinue | Remove-Item -Force
& $synth key ctrl+shift+3
$toast = Wait-Window 'SnapEye' 20
for ($i = 0; $i -lt 40 -and -not (Get-ChildItem $desktop -Filter 'SnapEye *.png' -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Milliseconds 250 }
$shots = @(Get-ChildItem $desktop -Filter 'SnapEye *.png' -ErrorAction SilentlyContinue)
Check ($shots.Count -ge 1 -and $shots[0].Length -gt 1000) "Ctrl+Shift+3 saved a screenshot ($($shots[0].Name))" 'Ctrl+Shift+3 saved nothing'
Check ($toast -ne [IntPtr]::Zero) 'a preview appears in the corner' 'no preview window appeared'
if ($toast -ne [IntPtr]::Zero) { Start-Sleep -Seconds 1; Snap $toast 'app-preview'; Close-Window $toast }

# ---- the area picker through the app: drag, and a file of exactly that size appears
Start-Sleep -Seconds 2
Remove-Item $ready -ErrorAction SilentlyContinue
$before = @(Get-ChildItem $desktop -Filter 'SnapEye *.png').Count
& $synth key ctrl+shift+4
for ($i = 0; $i -lt 120 -and -not (Test-Path $ready); $i++) { Start-Sleep -Milliseconds 250 }
Start-Sleep -Milliseconds 400
& $synth drag 150 150 550 450
for ($i = 0; $i -lt 40 -and @(Get-ChildItem $desktop -Filter 'SnapEye *.png').Count -le $before; $i++) { Start-Sleep -Milliseconds 250 }
$new = @(Get-ChildItem $desktop -Filter 'SnapEye *.png' | Sort-Object LastWriteTime | Select-Object -Last 1)
if (@(Get-ChildItem $desktop -Filter 'SnapEye *.png').Count -gt $before) {
    $img = [System.Drawing.Bitmap]::new($new[0].FullName); $dim = "$($img.Width)x$($img.Height)"; $img.Dispose()
    Check ($dim -eq '400x300') 'Ctrl+Shift+4 then a drag saved a 400x300 picture' "the area capture is $dim, wanted 400x300"
} else { Fail 'Ctrl+Shift+4 then a drag saved nothing' }
$t2 = Find 'SnapEye'; if ($t2 -ne [IntPtr]::Zero) { Close-Window $t2 }

# ---- recording from the shortcut
Get-ChildItem $desktop -Filter 'SnapEye *.mp4' -ErrorAction SilentlyContinue | Remove-Item -Force
& $synth key ctrl+shift+6
Start-Sleep -Seconds 5
& $synth key ctrl+shift+6
$vid = $null
for ($i = 0; $i -lt 80 -and -not $vid; $i++) { Start-Sleep -Milliseconds 250; $vid = Get-ChildItem $desktop -Filter 'SnapEye *.mp4' -ErrorAction SilentlyContinue | Where-Object { $_.Length -gt 1000 } | Select-Object -First 1 }
Check ($null -ne $vid) 'Ctrl+Shift+6 starts and stops a recording' 'recording from the shortcut produced no video'
if ($vid) {
    Start-Sleep -Seconds 2
    $pr = (& $probe $vid.FullName '--fps' '60' 2>&1 | Out-String).Trim()
    $pr -split "`r?`n" | ForEach-Object { Write-Host "    $_" }
    Check ($LASTEXITCODE -eq 0) 'and the recording checks out' 'the recording failed its checks'
    Copy-Item $vid.FullName "$OutDir/app-recording.mp4"
}
$t3 = Find 'SnapEye'; if ($t3 -ne [IntPtr]::Zero) { Snap $t3 'app-recording-toast'; Close-Window $t3 }

# ---- starting it again does not start a second copy; it brings up the settings instead
$count = (Running).Count
Start-Process $app | Out-Null
$again = Wait-Window 'SnapEye Settings' 30
Check ($again -ne [IntPtr]::Zero) 'starting SnapEye again opens its settings' 'a second launch did nothing visible'
Start-Sleep -Seconds 2
Check ((Running).Count -le $count) "and no second copy keeps running ($((Running).Count) process(es), was $count)" 'a second copy is running'
if ($again -ne [IntPtr]::Zero) { Close-Window $again }

# ---- quit: stop it before the install test
Get-Process SnapEye -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Seconds 2

# ---- install and uninstall, as a standard user, leaving nothing behind
$dirI = Join-Path $env:LOCALAPPDATA 'Programs\SnapEye'
$unKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\SnapEye'
$link = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\SnapEye.lnk'
(Start-Process $app -ArgumentList '--install', '--quiet' -PassThru).WaitForExit(60000) | Out-Null
Start-Sleep -Seconds 2
Check ((Test-Path "$dirI\SnapEye.exe") -and (Test-Path "$dirI\snapeye-cli.exe")) 'install copied the app and the command-line tool' 'the files were not copied'
$u = Get-ItemProperty $unKey -ErrorAction SilentlyContinue
Check ($u -and $u.DisplayName -eq 'SnapEye' -and $u.UninstallString -like '*--uninstall*') "it is listed in Settings > Apps (version $($u.DisplayVersion))" 'no Settings > Apps entry'
Check ((Get-ItemProperty HKCU:\Environment).Path -like "*Programs\SnapEye*") 'the command-line tool is on the PATH' 'not on the PATH'
Check (Test-Path $link) 'there is a Start menu shortcut' 'no Start menu shortcut'
Check ((Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run').SnapEye -like '*Programs\SnapEye\SnapEye.exe*--background*') 'it starts with Windows' 'no start-with-Windows entry'
& "$dirI\snapeye-cli.exe" --version
# The installed copy runs, and uninstalling stops it.
$inst = Start-Process "$dirI\SnapEye.exe" -ArgumentList '--background' -PassThru
Start-Sleep -Seconds 6
Check (-not $inst.HasExited) 'the installed copy runs' 'the installed copy exited'
(Start-Process "$dirI\SnapEye.exe" -ArgumentList '--uninstall', '--quiet' -PassThru).WaitForExit(60000) | Out-Null
Start-Sleep -Seconds 9
Check ((Running).Count -eq 0) 'uninstalling stopped the running copy' 'SnapEye is still running after uninstall'
Check (-not (Test-Path "$dirI\SnapEye.exe")) 'the files are gone' 'files were left behind'
Check (-not (Test-Path $unKey)) 'the Settings > Apps entry is gone' 'the Settings > Apps entry is still there'
Check (-not ((Get-ItemProperty HKCU:\Environment).Path -like "*Programs\SnapEye*")) 'the PATH entry is gone' 'the PATH entry is still there'
Check (-not (Test-Path $link)) 'the Start menu shortcut is gone' 'the Start menu shortcut is still there'
Check (-not (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run').SnapEye) 'the start-with-Windows entry is gone' 'the start-with-Windows entry is still there'
Finish
