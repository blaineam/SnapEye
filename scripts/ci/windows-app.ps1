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
$env:SNAPEYE_NO_DEMO = '1'         # the Studio checks expect the engine's own starting scenes
$env:SNAPEYE_NO_DIALOG = '1'       # no message boxes
$env:SNAPEYE_TEST_PLAN = 'active'  # Studio records here, so it needs a plan (the gate itself is tested in the engine and the page)

Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class Win {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowW(string cls, string title);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint msg, IntPtr w, IntPtr l);
}
'@
# Reads a saved picture: the red box markup draws, and how many neighbouring pixels are identical
# (a checkerboard has none until something pixelates it).
$null = [System.Drawing.Bitmap].Assembly
$gdiRefs = @([AppDomain]::CurrentDomain.GetAssemblies() | Where-Object {
    -not $_.IsDynamic -and $_.Location -and $_.GetName().Name -match '^(System\.Drawing|System\.Private\.Windows)'
} | ForEach-Object { $_.Location })
Add-Type -ReferencedAssemblies $gdiRefs -TypeDefinition @'
using System; using System.Drawing;
public static class Px {
    public static string Analyze(string path) {
        using (var b = new Bitmap(path)) {
            int minX = int.MaxValue, minY = int.MaxValue, maxX = -1, maxY = -1, red = 0, same = 0;
            for (int y = 0; y < b.Height; y++) for (int x = 0; x < b.Width; x++) {
                var c = b.GetPixel(x, y);
                if (c.R > 200 && c.G < 90 && c.B < 120) { red++; if (x < minX) minX = x; if (x > maxX) maxX = x; if (y < minY) minY = y; if (y > maxY) maxY = y; }
                if (x > 0) { var d = b.GetPixel(x - 1, y); if (d.R == c.R && d.G == c.G && d.B == c.B) same++; }
            }
            return b.Width + " " + b.Height + " " + red + " " + minX + " " + minY + " " + maxX + " " + maxY + " " + same;
        }
    }
}
'@
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Text; using System.Collections.Generic;
public static class WinList {
    delegate bool Cb(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumWindows(Cb cb, IntPtr l);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [StructLayout(LayoutKind.Sequential)] struct Rect { public int L, T, R, B; }
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out Rect r);
    public static string Center(long h) { Rect r; GetWindowRect((IntPtr)h, out r); return ((r.L + r.R) / 2) + " " + ((r.T + r.B) / 2); }
    public static string EdgeOfBar(long h) { Rect r; GetWindowRect((IntPtr)h, out r); return (r.L + 25) + " " + (r.B - 44); }
    public static long Find(string title) {
        long found = 0;
        EnumWindows((h, l) => { var s = new StringBuilder(256); GetWindowTextW(h, s, 256); if (s.ToString() == title && IsWindowVisible(h)) { found = (long)h; return false; } return true; }, IntPtr.Zero);
        return found;
    }
    public static string Dump(int pid) {
        var o = new List<string>();
        EnumWindows((h, l) => { uint p; GetWindowThreadProcessId(h, out p); if (p == pid) { var s = new StringBuilder(256); GetWindowTextW(h, s, 256); o.Add(h + " visible=" + IsWindowVisible(h) + " title='" + s + "'"); } return true; }, IntPtr.Zero);
        return string.Join("\n", o);
    }
}
'@
# A visible top-level window with exactly this title, or 0.
function Find([string]$title) { return [IntPtr][WinList]::Find($title) }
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
$t0 = Get-Date
$settings = Wait-Window 'SnapEye Settings' 60
Write-Host "    settings window after $([int]((Get-Date) - $t0).TotalSeconds) s"
Check ($settings -ne [IntPtr]::Zero) 'first run opens the settings window' 'the settings window never appeared (does this machine have WebView2?)'
if ($settings -eq [IntPtr]::Zero) { Get-Process SnapEye -ErrorAction SilentlyContinue | Out-String | Write-Host; Write-Host '--- app.log'; Get-Content (Join-Path $data 'app.log') -ErrorAction SilentlyContinue | Write-Host
    Write-Host '--- web view processes'; Get-Process msedgewebview2 -ErrorAction SilentlyContinue | Select-Object Id, MainWindowTitle | Out-String | Write-Host
    Write-Host '--- windows of SnapEye'; [WinList]::Dump($p.Id) | Write-Host
    & $cli shot --display 0 -o "$OutDir/app-failed.png" 2>&1 | Out-Null
    Finish }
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
    # Like a person would: click the toolbar's own padding (not a button) so it has the keyboard, then press Esc.
    $c = [WinList]::EdgeOfBar([int64]$bar) -split ' '
    & $synth click $c[0] $c[1]
    Start-Sleep -Milliseconds 500
    $closed = $false
    for ($try = 0; $try -lt 3 -and -not $closed; $try++) { & $synth key esc; $closed = Wait-NoWindow 'SnapEye Toolbar' 4 }
    Check $closed 'Esc closes the toolbar' 'Esc did not close the toolbar'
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
# The trim check below keeps 1 s to 3 s, so the clip must be well over 3 s. The desktop is still, and a
# slow runner can start capturing late or deliver few frames from a still screen, so keep something
# moving on screen while recording, check the clip's length, and record again (up to three times) if
# it is too short.
$vid = $null
for ($attempt = 1; $attempt -le 3; $attempt++) {
    Get-ChildItem $desktop -Filter 'SnapEye *.mp4' -ErrorAction SilentlyContinue | Remove-Item -Force
    $mover = Start-Process (Join-Path $Dir 'testgame.exe') -ArgumentList '--mode', 'borderless', '--animate', '--seconds', '30' -PassThru
    Start-Sleep -Seconds 3
    & $synth key ctrl+shift+6
    Start-Sleep -Seconds 10
    & $synth key ctrl+shift+6
    $vid = $null
    # The recorder finalises after the stop press (a software encoder can be behind); wait up to 90 s for the file,
    # then until its size stops changing, so the checks never read a clip that is still being written.
    for ($i = 0; $i -lt 360 -and -not $vid; $i++) { Start-Sleep -Milliseconds 250; $vid = Get-ChildItem $desktop -Filter 'SnapEye *.mp4' -ErrorAction SilentlyContinue | Where-Object { $_.Length -gt 1000 } | Select-Object -First 1 }
    if ($vid) { $last = -1; for ($i = 0; $i -lt 120; $i++) { $now = (Get-Item $vid.FullName).Length; if ($now -eq $last) { break }; $last = $now; Start-Sleep -Seconds 1 } }
    if (-not $mover.HasExited) { Stop-Process -Id $mover.Id -Force }
    if (-not $vid) { Write-Host "attempt ${attempt}: no recording was written"; continue }
    $len = (& $probe $vid.FullName '--min-length' '5' 2>&1 | Out-String).Trim()
    Write-Host "attempt ${attempt}: $($len -replace '\r?\n', ' | ')"
    if ($LASTEXITCODE -eq 0) { break }
    Write-Host "attempt ${attempt}: the clip is too short for the trim check; recording again"
    $vid = $null
}
Check ($null -ne $vid) 'Ctrl+Shift+6 starts and stops a recording' 'recording from the shortcut produced no video'
if ($vid) {
    Start-Sleep -Seconds 2
    $pr = (& $probe $vid.FullName '--fps' '60' 2>&1 | Out-String).Trim()
    $pr -split "`r?`n" | ForEach-Object { Write-Host "    $_" }
    Check ($LASTEXITCODE -eq 0) 'and the recording checks out' 'the recording failed its checks'
    Copy-Item $vid.FullName "$OutDir/app-recording.mp4"
}
$t3 = Find 'SnapEye'; if ($t3 -ne [IntPtr]::Zero) { Snap $t3 'app-recording-toast'; Close-Window $t3 }

# ---- markup: open a picture, draw a box and hide a patch, save; the saved file has both
$mkSrc = Join-Path (Resolve-Path $OutDir) 'markup-source.png'
$bmp = [System.Drawing.Bitmap]::new(400, 300)
for ($y = 0; $y -lt 300; $y++) { for ($x = 0; $x -lt 400; $x++) { $v = if (($x + $y) % 2 -eq 0) { 0 } else { 255 }; $bmp.SetPixel($x, $y, [System.Drawing.Color]::FromArgb($v, $v, $v)) } }
$bmp.Save($mkSrc, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
Get-ChildItem $OutDir -Filter 'markup-source markup*' -ErrorAction SilentlyContinue | Remove-Item -Force
function Open-Markup {
    Start-Process $app -ArgumentList '--markup', "`"$mkSrc`"" | Out-Null
    $w = Wait-Window 'SnapEye Markup' 30
    if ($w -ne [IntPtr]::Zero) { Start-Sleep -Seconds 3; $c = [WinList]::Center([int64]$w) -split ' '; & $synth click $c[0] $c[1]; Start-Sleep -Milliseconds 500 }
    return $w
}
$mk = Open-Markup
Check ($mk -ne [IntPtr]::Zero) 'a second launch with --markup opens the markup window' 'the markup window did not open'
if ($mk -ne [IntPtr]::Zero) {
    Snap $mk 'app-markup'
    $c = [WinList]::Center([int64]$mk) -split ' '; $cx = [int]$c[0]; $cy = [int]$c[1]
    & $synth key r; Start-Sleep -Milliseconds 300
    & $synth drag ($cx - 100) ($cy - 90) ($cx + 60) ($cy - 10); Start-Sleep -Milliseconds 500
    & $synth key p; Start-Sleep -Milliseconds 300
    & $synth drag ($cx - 100) ($cy + 10) ($cx + 60) ($cy + 80); Start-Sleep -Milliseconds 700
    Snap $mk 'app-markup-drawn'
    & $synth key ctrl+s
    $out = $null
    for ($i = 0; $i -lt 60 -and -not $out; $i++) { Start-Sleep -Milliseconds 250; $out = Get-ChildItem $OutDir -Filter 'markup-source markup*.png' -ErrorAction SilentlyContinue | Select-Object -First 1 }
    Check ($null -ne $out) 'Ctrl+S saves a copy next to the original' 'no marked-up copy was saved'
    if ($out) {
        $a = ([Px]::Analyze($out.FullName) -split ' ') | ForEach-Object { [int]$_ }
        Write-Host "    saved $($out.Name): size $($a[0])x$($a[1]), red $($a[2]) px, box $($a[3]),$($a[4])-$($a[5]),$($a[6]), equal neighbours $($a[7])"
        Check ($a[0] -eq 400 -and $a[1] -eq 300) 'the copy is the same size as the picture' "the copy is $($a[0])x$($a[1])"
        $bw = $a[5] - $a[3] + 1; $bh = $a[6] - $a[4] + 1
        Check ($a[2] -gt 400 -and [math]::Abs($bw - 160) -le 8 -and [math]::Abs($bh - 80) -le 8) "the dragged box is burnt in (${bw}x${bh}, about 160x80)" "no red box of about 160x80 in the copy (red $($a[2]) px, box ${bw}x${bh})"
        Check ($a[7] -gt 4000) "the pixelated patch is flat ($($a[7]) identical neighbours, the original has none)" "nothing was hidden: $($a[7]) identical neighbours"
        $orig = [Px]::Analyze($mkSrc) -split ' '
        Check ([int]$orig[7] -eq 0 -and [int]$orig[2] -eq 0) 'and the original was not touched' 'the original picture changed'
    }
    Check (Wait-NoWindow 'SnapEye Markup' 15) 'saving closes the markup window' 'the markup window stayed open'
    $t4 = Find 'SnapEye'; if ($t4 -ne [IntPtr]::Zero) { Close-Window $t4 }
}
# Undo takes a mark back out, and Esc closes an untouched picture at once.
$mk = Open-Markup
if ($mk -ne [IntPtr]::Zero) {
    $c = [WinList]::Center([int64]$mk) -split ' '; $cx = [int]$c[0]; $cy = [int]$c[1]
    & $synth key r; Start-Sleep -Milliseconds 300
    & $synth drag ($cx - 100) ($cy - 90) ($cx + 60) ($cy - 10); Start-Sleep -Milliseconds 500
    & $synth key ctrl+z; Start-Sleep -Milliseconds 500
    # The keystroke can land before the window has the keyboard (the first save passed the same way, so this is
    # timing, not the file name): wait up to 15 s, then give the window focus again and press once more.
    $out2 = $null
    for ($try = 0; $try -lt 2 -and -not $out2; $try++) {
        if ($try -eq 1) {
            Snap $mk 'app-markup-second-save'
            Write-Host '    no second copy after 15 s: giving the window focus and pressing Ctrl+S again'
            $c2 = [WinList]::Center([int64]$mk) -split ' '; & $synth click $c2[0] $c2[1]; Start-Sleep -Milliseconds 500; & $synth key ctrl+s
        }
        else { & $synth key ctrl+s }
        for ($i = 0; $i -lt 60 -and -not $out2; $i++) { Start-Sleep -Milliseconds 250; $out2 = Get-ChildItem $OutDir -Filter 'markup-source markup 2.png' -ErrorAction SilentlyContinue | Select-Object -First 1 }
    }
    $listing = (Get-ChildItem $OutDir -Filter 'markup-source*' -ErrorAction SilentlyContinue | ForEach-Object { "$($_.Name) ($($_.Length) bytes)" }) -join ', '
    Check ($null -ne $out2) 'a second save gets its own name (markup 2)' "the second copy was not saved as `"markup 2`"; the folder has: $listing; the markup window is $(if ((Find 'SnapEye Markup') -ne [IntPtr]::Zero) { 'still open' } else { 'closed' })"
    if ($out2) { $a = ([Px]::Analyze($out2.FullName) -split ' ') | ForEach-Object { [int]$_ }; Check ($a[2] -eq 0) 'Ctrl+Z took the box back out before saving' "the undone box is still in the copy ($($a[2]) px)" }
    $t5 = Find 'SnapEye'; if ($t5 -ne [IntPtr]::Zero) { Close-Window $t5 }
}
$mk = Open-Markup
if ($mk -ne [IntPtr]::Zero) {
    & $synth key esc
    Check (Wait-NoWindow 'SnapEye Markup' 10) 'Esc closes a picture nothing was drawn on' 'Esc did not close the untouched markup window'
}

# ---- trim: open the recording, keep 1 s to 3 s with the keyboard, save; the copy is 2 s long
if ($vid) {
    $tvSrc = Join-Path (Resolve-Path $OutDir) 'app-recording.mp4'
    Get-ChildItem $OutDir -Filter 'app-recording trimmed*' -ErrorAction SilentlyContinue | Remove-Item -Force
    Start-Process $app -ArgumentList '--trim', "`"$tvSrc`"" | Out-Null
    $tw = Wait-Window 'SnapEye Trim' 30
    Check ($tw -ne [IntPtr]::Zero) 'a second launch with --trim opens the trim window' 'the trim window did not open'
    if ($tw -ne [IntPtr]::Zero) {
        Start-Sleep -Seconds 5
        $c = [WinList]::Center([int64]$tw) -split ' '; & $synth click $c[0] ([int]$c[1] + 330); Start-Sleep -Milliseconds 500
        Snap $tw 'app-trim'
        # Set 1 s to 3 s, then read what the app planned from its own log; if the keys did not land (a slow
        # machine can lag behind them), go back to the start and set them again, up to three times.
        $applog = Join-Path $data 'app.log'
        $planned = $false
        for ($try = 1; $try -le 3 -and -not $planned; $try++) {
            1..5 | ForEach-Object { & $synth key shift+left; Start-Sleep -Milliseconds 400 }
            & $synth key shift+right; Start-Sleep -Milliseconds 900
            & $synth key i; Start-Sleep -Milliseconds 400
            & $synth key shift+right; Start-Sleep -Milliseconds 900
            & $synth key shift+right; Start-Sleep -Milliseconds 900
            & $synth key o; Start-Sleep -Milliseconds 1200
            $last = (Get-Content $applog -ErrorAction SilentlyContinue | Where-Object { $_ -like 'trim plan:*' } | Select-Object -Last 1)
            Write-Host "    attempt ${try}: $last"
            if ($last -match 'will cut (\d+)\.\.(\d+) us' -and ([int64]$Matches[2] - [int64]$Matches[1]) -ge 1900000 -and ([int64]$Matches[2] - [int64]$Matches[1]) -le 2100000) { $planned = $true }
        }
        Check $planned 'the trim window planned a 2 s cut (1 s to 3 s) before saving' 'the trim window never planned a 2 s cut; see the attempts above'
        Snap $tw 'app-trim-set'
        & $synth key ctrl+s
        $tout = $null
        for ($i = 0; $i -lt 120 -and -not $tout; $i++) { Start-Sleep -Milliseconds 250; $tout = Get-ChildItem $OutDir -Filter 'app-recording trimmed*.mp4' -ErrorAction SilentlyContinue | Where-Object { $_.Length -gt 1000 } | Select-Object -First 1 }
        Check ($null -ne $tout) 'Ctrl+S in the trim window saves a trimmed copy next to the recording' 'no trimmed copy was saved'
        if ($tout) {
            Start-Sleep -Seconds 2
            $pr = (& $probe $tout.FullName '--length' '2' 2>&1 | Out-String).Trim()
            $pr -split "`r?`n" | ForEach-Object { Write-Host "    $_" }
            Check ($LASTEXITCODE -eq 0) 'the trimmed copy is 2 s long, starts at zero and decodes' 'the trimmed copy failed its checks'
        }
        Get-Content $applog -ErrorAction SilentlyContinue | Where-Object { $_ -like 'trim *' } | Select-Object -Last 6 | ForEach-Object { Write-Host "    log: $_" }
        Snap $tw 'app-trim-saved'
        # Pictures from the recording: mark two moments, save them together (Shift+S), then the frame on screen (S).
        Get-ChildItem $OutDir -Filter 'app-recording frame*' -ErrorAction SilentlyContinue | Remove-Item -Force
        1..9 | ForEach-Object { & $synth key shift+left; Start-Sleep -Milliseconds 150 }
        & $synth key shift+right; Start-Sleep -Milliseconds 600; & $synth key m; Start-Sleep -Milliseconds 400
        & $synth key shift+right; Start-Sleep -Milliseconds 600; & $synth key shift+right; Start-Sleep -Milliseconds 600; & $synth key m; Start-Sleep -Milliseconds 600
        Snap $tw 'app-trim-marked'
        & $synth key shift+s
        $f1 = Join-Path $OutDir 'app-recording frame 01.png'; $f2 = Join-Path $OutDir 'app-recording frame 02.png'; $f3 = Join-Path $OutDir 'app-recording frame 03.png'
        for ($i = 0; $i -lt 120 -and -not (Test-Path $f2); $i++) { Start-Sleep -Milliseconds 250 }
        Start-Sleep -Seconds 1
        Check ((Test-Path $f1) -and (Test-Path $f2)) 'Shift+S saves every marked moment, numbered in order, next to the recording' 'the marked pictures were not saved'
        & $synth key s
        for ($i = 0; $i -lt 120 -and -not (Test-Path $f3); $i++) { Start-Sleep -Milliseconds 250 }
        Start-Sleep -Seconds 1
        Check (Test-Path $f3) 'S saves just the frame on screen' 'the frame on screen was not saved'
        if ((Test-Path $f1) -and (Test-Path $f2)) {
            Add-Type -AssemblyName System.Windows.Forms; $screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
            $img = [System.Drawing.Bitmap]::new((Resolve-Path $f1).Path); $dim = "$($img.Width)x$($img.Height)"; $img.Dispose()
            Check ($dim -eq "$($screen.Width)x$($screen.Height)") "the pictures are full size ($dim)" "the picture is $dim, the screen is $($screen.Width)x$($screen.Height)"
            Check ((Get-FileHash $f1).Hash -ne (Get-FileHash $f2).Hash) 'two different moments give two different pictures' 'the two marked pictures are the same'
        }
        Get-Content $applog -ErrorAction SilentlyContinue | Where-Object { $_ -like 'trim still:*' } | Select-Object -Last 4 | ForEach-Object { Write-Host "    log: $_" }
        Close-Window $tw
    }
}

# ---- a picture taken from a video is the right way up and the right colour: compare it with a screenshot
# of the same still screen (the test game's patches are not symmetric).
$cli = Join-Path $Dir 'snapeye-cli.exe'
$still = Start-Process (Join-Path $Dir 'testgame.exe') -ArgumentList '--mode', 'borderless', '--seconds', '40' -PassThru
try {
    Start-Sleep -Seconds 4
    $sv = Join-Path $OutDir 'still-source.mp4'; $shotPng = Join-Path $OutDir 'still-screen.png'
    Remove-Item $sv, $shotPng, (Join-Path $OutDir 'still-source frame*') -ErrorAction SilentlyContinue
    $said = (& $cli record --display 0 --seconds 3 --fps 30 --no-cursor --audio none -o $sv 2>&1 | Out-String)
    $said += (& $cli shot --display 0 -o $shotPng 2>&1 | Out-String)
    $said += (& $cli trim $sv --still 1.5 2>&1 | Out-String)
    Write-Host ($said -replace '\r?\n', ' | ')
    $sf = Join-Path $OutDir 'still-source frame 01.png'
    if ((Test-Path $sf) -and (Test-Path $shotPng)) {
        $a = [System.Drawing.Bitmap]::new((Resolve-Path $sf).Path); $b = [System.Drawing.Bitmap]::new((Resolve-Path $shotPng).Path)
        $worst = 0; $n = 0
        if (($a.Width -eq $b.Width) -and ($a.Height -eq $b.Height)) {
            foreach ($gx in 1..19) { foreach ($gy in 1..19) {
                $x = [int]($a.Width * $gx / 20); $y = [int]($a.Height * $gy / 20)
                # Only flat places: a point on an edge differs by a pixel of compression, not by being wrong.
                $c = $b.GetPixel($x, $y); $flat = $true
                foreach ($d in @(@(-6, 0), @(6, 0), @(0, -6), @(0, 6))) { $o = $b.GetPixel($x + $d[0], $y + $d[1]); if ([math]::Abs($o.R - $c.R) + [math]::Abs($o.G - $c.G) + [math]::Abs($o.B - $c.B) -gt 6) { $flat = $false } }
                if (-not $flat) { continue }
                $e = $a.GetPixel($x, $y); $n++
                $worst = [math]::Max($worst, [math]::Max([math]::Abs($e.R - $c.R), [math]::Max([math]::Abs($e.G - $c.G), [math]::Abs($e.B - $c.B))))
            } }
        }
        $dims = "$($a.Width)x$($a.Height) against $($b.Width)x$($b.Height)"; $a.Dispose(); $b.Dispose()
        Check (($n -gt 100) -and ($worst -le 24)) "a still from the video matches the screen (worst difference $worst of 255 over $n points, $dims)" "a still from the video does not match the screen (worst difference $worst over $n points, $dims)"
    } else { Fail "no still or screenshot was written: $said" }
} finally {
    if (-not $still.HasExited) { Stop-Process -Id $still.Id -Force }
}

# ---- starting it again does not start a second copy; it brings up the settings instead
$count = (Running).Count
Start-Process $app | Out-Null
$again = Wait-Window 'SnapEye Settings' 30
Check ($again -ne [IntPtr]::Zero) 'starting SnapEye again opens its settings' 'a second launch did nothing visible'
# The second launch hands over to the first and exits; on a busy runner that takes a few seconds.
for ($i = 0; $i -lt 20 -and (Running).Count -gt $count; $i++) { Start-Sleep -Milliseconds 500 }
$left = (Running).Count
$what = if ($left -gt $count) { (Get-CimInstance Win32_Process -Filter "Name='SnapEye.exe'" -ErrorAction SilentlyContinue | ForEach-Object { "$($_.ProcessId) started $($_.CreationDate.ToString('HH:mm:ss')): $($_.CommandLine)" }) -join ' | ' } else { '' }
Check ($left -le $count) "and no second copy keeps running ($left process(es), was $count)" "a second copy is running ($left process(es), was $count): $what"
if ($again -ne [IntPtr]::Zero) { Close-Window $again }

# ---- the phone remote: off by default, then on, paired and driven over TLS like the phone apps do
Check ($null -ne (Get-NetTCPConnection -LocalPort 7878 -State Listen -ErrorAction SilentlyContinue) -eq $false) 'the phone remote is off until it is turned on' 'port 7878 was open before the remote was enabled'
Get-Process SnapEye -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Seconds 2
$cfg = Get-Content (Join-Path $data 'settings.json') -Raw | ConvertFrom-Json
$cfg.remote.enabled = $true
$cfg.capture_delay_seconds = 3                    # the countdown, tested below
$cfg.replay.enabled = $true; $cfg.replay.seconds = 6   # the replay buffer starts with the app
$cfg | ConvertTo-Json -Depth 10 | Set-Content (Join-Path $data 'settings.json')
$errLog = Join-Path $env:RUNNER_TEMP 'app-stderr.txt'
# The web views listen for a debugger on 9222, so a blank Studio window can be asked what went wrong.
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9222'
$env:SNAPEYE_WEBVIEW_DEBUG_PORT = '9222'   # the app passes the port to its web views itself (the variable above is overridden)
# A web view browser process left over from an earlier launch (they linger after the app exits) is shared by
# every app with the same data folder, and it keeps ITS arguments: ours would be ignored and port 9222 never open.
# A folder of its own for this launch always starts a browser process that has them.
Get-Process msedgewebview2 -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Start-Sleep -Seconds 1
$env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $env:RUNNER_TEMP ('webview-' + [guid]::NewGuid().ToString('N'))
$env:SNAPEYE_PICK_FILE = ''   # the file window answers 'cancelled' at once instead of waiting for a person
$p = Start-Process $app -ArgumentList '--background' -PassThru -RedirectStandardError $errLog -RedirectStandardOutput (Join-Path $env:RUNNER_TEMP 'app-stdout.txt')
$base = 'https://127.0.0.1:7878'
$plain = 'http://127.0.0.1:7878'
$up = $false; $notice = $null
for ($i = 0; $i -lt 60 -and -not $up; $i++) { Start-Sleep -Milliseconds 500; try { $notice = Invoke-WebRequest "$plain/" -UseBasicParsing -SkipHttpErrorCheck; $up = $true } catch {} }
Check $up 'the remote answers on port 7878 once it is on' 'the remote never started'
Check ($up -and $notice.StatusCode -eq 410 -and $notice.Content -like '*SnapEye app*') 'plain http only gets the page that says to use the apps' "plain http gave $($notice.StatusCode)"
# A client that accepts one server key and no other (TLS 1.3), as the phone apps do. Written in C# because
# the check runs on a thread that has no PowerShell runspace.
Add-Type -TypeDefinition @'
using System; using System.Net.Http; using System.Net.Security; using System.Security.Authentication;
using System.Security.Cryptography; using System.Security.Cryptography.X509Certificates;
public static class PinnedHttp {
    public static HttpClient Client(string pin) {
        var h = new SocketsHttpHandler { AllowAutoRedirect = false, UseCookies = false, UseProxy = false, PooledConnectionIdleTimeout = TimeSpan.FromSeconds(5) };
        h.SslOptions = new SslClientAuthenticationOptions {
            EnabledSslProtocols = SslProtocols.Tls13,
            RemoteCertificateValidationCallback = (sender, cert, chain, errors) => {
                var c = cert as X509Certificate2;
                if (c == null) return false;
                using (var key = c.GetECDsaPublicKey()) {
                    var hash = SHA256.HashData(key.ExportSubjectPublicKeyInfo());
                    return Convert.ToBase64String(hash).TrimEnd('=').Replace('+', '-').Replace('/', '_') == pin;
                }
            }
        };
        return new HttpClient(h) { Timeout = TimeSpan.FromSeconds(30) };
    }
}
'@
$script:http = $null
# Run a JavaScript expression in one of the app's pages through the web view's debugger (awaiting a promise); returns its value.
function Invoke-AppPage([string]$page, [string]$expr) {
    # The debugging port opens a moment after the window does: ask again for a few seconds before giving up.
    $pg = $null
    for ($try = 0; $try -lt 20 -and -not $pg; $try++) {
        try { $pages = Invoke-RestMethod 'http://127.0.0.1:9222/json' -TimeoutSec 5; $pg = @($pages | Where-Object { $_.url -like "*$page*" })[0] } catch { $lastErr = $_.Exception.Message }
        if (-not $pg) { Start-Sleep -Milliseconds 500 }
    }
    if (-not $pg) {
        # Say what is listening, so a closed port can be told from a page that is not there.
        $listen = (netstat -ano | Select-String ':9222') -join '; '
        $wv = (Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" -ErrorAction SilentlyContinue | Where-Object { $_.CommandLine -notmatch '--type=' } | ForEach-Object { "$($_.ProcessId): $($_.CommandLine)" }) -join ' | '
        throw "the web view's debugging port 9222 is not answering ($lastErr). Listening: [$listen]. Web view browser processes: [$wv]"
    }
    $ws = [System.Net.WebSockets.ClientWebSocket]::new()
    # GetResult() of a plain task writes an object into a function's output: swallow it, or the value comes back as a list
    $null = $ws.ConnectAsync([Uri]$pg.webSocketDebuggerUrl, [Threading.CancellationToken]::None).GetAwaiter().GetResult()
    $msg = (@{ id = 1; method = 'Runtime.evaluate'; params = @{ expression = $expr; awaitPromise = $true; returnByValue = $true } } | ConvertTo-Json -Depth 5 -Compress)
    $bytes = [Text.Encoding]::UTF8.GetBytes($msg)
    $null = $ws.SendAsync([ArraySegment[byte]]::new($bytes), 'Text', $true, [Threading.CancellationToken]::None).GetAwaiter().GetResult()
    $buf = New-Object byte[] 65536
    $whole = [IO.MemoryStream]::new()   # a Studio state is bigger than one frame
    do {
        $r = $ws.ReceiveAsync([ArraySegment[byte]]::new($buf), [Threading.CancellationToken]::None).GetAwaiter().GetResult()
        $whole.Write($buf, 0, $r.Count)
    } until ($r.EndOfMessage)
    $ws.Dispose()
    $value = ([Text.Encoding]::UTF8.GetString($whole.ToArray()) | ConvertFrom-Json).result.result.value
    # One string, whatever came back (an array here would make a [bool] check fail to convert).
    return [string](@($value) -join ' ')
}
function Invoke-StudioPage([string]$expr) { return Invoke-AppPage 'studio' $expr }

# Ask the Studio page itself (through the web view's debugging port) why it looks blank.
function Show-WebViewDiagnostics {
    try {
        $pages = Invoke-RestMethod 'http://127.0.0.1:9222/json' -TimeoutSec 5
        Write-Host "    web view pages: $(@($pages | ForEach-Object { $_.url }) -join ', ')"
        $pg = @($pages | Where-Object { $_.url -like '*studio*' })[0]
        if (-not $pg) { Write-Host '    (no Studio page in the web view)'; return }
        $ws = [System.Net.WebSockets.ClientWebSocket]::new()
        $ws.ConnectAsync([Uri]$pg.webSocketDebuggerUrl, [Threading.CancellationToken]::None).GetAwaiter().GetResult()
        $id = 0
        foreach ($expr in @('document.readyState', '(window.__TAURI__ !== undefined)', 'JSON.stringify(window.__studioErrors || [])', 'document.body.innerText.slice(0, 400)', 'JSON.stringify(Array.from(document.scripts).map(function (x) { return x.src }))')) {
            $id++
            $msg = (@{ id = $id; method = 'Runtime.evaluate'; params = @{ expression = $expr; returnByValue = $true } } | ConvertTo-Json -Depth 5 -Compress)
            $bytes = [Text.Encoding]::UTF8.GetBytes($msg)
            $ws.SendAsync([ArraySegment[byte]]::new($bytes), 'Text', $true, [Threading.CancellationToken]::None).GetAwaiter().GetResult()
            $buf = New-Object byte[] 65536
            $r = $ws.ReceiveAsync([ArraySegment[byte]]::new($buf), [Threading.CancellationToken]::None).GetAwaiter().GetResult()
            Write-Host "    $expr => $([Text.Encoding]::UTF8.GetString($buf, 0, $r.Count))"
        }
        $ws.Dispose()
    } catch { Write-Host "    (could not read the web view: $($_.Exception.Message))" }
}

# A request over the pinned connection; $auth is a paired phone's "<device>.<secret>", or $null.
function Req([string]$method, [string]$path, $auth, [string]$body = $null, $client = $script:http) {
    $m = [System.Net.Http.HttpRequestMessage]::new([System.Net.Http.HttpMethod]::new($method), "$base$path")
    if ($auth) { [void]$m.Headers.TryAddWithoutValidation('Authorization', "SnapEye $auth") }
    if ($body) { $m.Content = [System.Net.Http.StringContent]::new($body, [System.Text.Encoding]::UTF8, 'application/json') }
    $r = $client.SendAsync($m).GetAwaiter().GetResult()
    [pscustomobject]@{ StatusCode = [int]$r.StatusCode; Content = $r.Content.ReadAsStringAsync().GetAwaiter().GetResult() }
}
# Pair as a phone does, with the person at the computer pressing Allow: the code and the answer come
# from the app's own Settings page. Returns the credential, and leaves $script:http pinned to the key.
function Pair-Phone {
    Start-Process $app | Out-Null
    $w = Wait-Window 'SnapEye Settings' 30
    if ($w -eq [IntPtr]::Zero) { throw 'the settings window did not open for pairing' }
    $json = ''
    for ($try = 0; $try -lt 20 -and -not $json.StartsWith('{'); $try++) {
        $json = Invoke-AppPage 'settings' "window.__TAURI__.core.invoke('remote_pair_code').then(function (c) { return JSON.stringify(c) }, function (e) { return 'error: ' + e })"
        if (-not $json.StartsWith('{')) { Start-Sleep -Milliseconds 500 }
    }
    if (-not $json.StartsWith('{')) { throw "no pairing code: $json" }
    $link = ($json | ConvertFrom-Json).link
    $q = @{}; foreach ($pair in (($link -split '\?', 2)[1] -split '&')) { $k, $v = $pair -split '=', 2; if (-not $q.ContainsKey($k)) { $q[$k] = [uri]::UnescapeDataString($v) } }
    Check ($link -like 'snapeye://pair?*' -and $q.v -eq '2' -and $q.p -eq '7878' -and $q.k.Length -eq 43 -and $q.c.Length -eq 32) 'the computer shows a pairing link with its key and a one-time code' "unexpected link: $link"
    $wrong = $false
    try { [void](Req GET '/api/state' $null $null ([PinnedHttp]::Client('A' * 43))) } catch { $wrong = $true }
    Check $wrong 'a phone that expects another key does not connect' 'a connection with the wrong key pin succeeded'
    $script:http = [PinnedHttp]::Client($q.k)
    $claim = Req POST '/pair' $null (@{ code = $q.c; name = 'CI phone' } | ConvertTo-Json -Compress)
    if ($claim.StatusCode -ne 200) { throw "claiming the code gave $($claim.StatusCode): $($claim.Content)" }
    $claim = $claim.Content | ConvertFrom-Json
    $asking = Invoke-AppPage 'settings' "window.__TAURI__.core.invoke('get_remote').then(function (r) { return r.pending ? r.pending.number : 'none' })"
    Check ($asking -eq $claim.number) 'the computer asks about the phone, showing the same number' "the phone shows $($claim.number), the computer $asking"
    $before = (Req GET "/pair/$($claim.ticket)" $null).Content | ConvertFrom-Json
    Check ($before.status -eq 'pending') 'nothing is given before someone chooses Allow' "before Allow: $($before.status)"
    [void](Invoke-AppPage 'settings' "window.__TAURI__.core.invoke('remote_answer', { number: '$($claim.number)', allow: true }).then(function () { return 'ok' }, function (e) { return String(e) })")
    $got = $null
    for ($try = 0; $try -lt 30 -and -not ($got -and $got.status -eq 'allowed'); $try++) { Start-Sleep -Milliseconds 500; $got = (Req GET "/pair/$($claim.ticket)" $null).Content | ConvertFrom-Json }
    Check ($got.status -eq 'allowed' -and $got.device -and $got.secret) 'after Allow the phone gets its own credential' "pairing ended as $($got.status)"
    Close-Window $w
    [void](Wait-NoWindow 'SnapEye Settings' 15)
    return "$($got.device).$($got.secret)"
}
if ($up) {
    $auth = Pair-Phone
    $no = Req GET '/' $null
    Check ($no.StatusCode -eq 401 -and -not $no.Content) 'an unpaired caller gets an empty 401' "unpaired gave $($no.StatusCode) [$($no.Content)]"
    $bad = Req GET '/api/state' "$(($auth -split '\.')[0]).$('0' * 64)"
    Check ($bad.StatusCode -eq 401 -and -not $bad.Content) 'and so does a wrong secret' "a wrong secret gave $($bad.StatusCode) [$($bad.Content)]"
    $st = (Req GET '/api/state' $auth).Content | ConvertFrom-Json
    Check ($st.controls.Count -ge 2 -and -not $st.live) 'the paired phone sees the buttons and ready' "unexpected state: $($st | ConvertTo-Json -Compress)"
    Check ((Req POST '/api/press' $auth '{"id":"quit"}').StatusCode -eq 422) 'a button the app does not offer is refused' 'an unknown button was accepted'
    Get-ChildItem $desktop -Filter 'SnapEye *' -ErrorAction SilentlyContinue | Remove-Item -Force
    $pressedAt = [DateTime]::UtcNow
    Check ((Req POST '/api/press' $auth '{"id":"screen"}').StatusCode -eq 200) 'pressing "Take a screenshot" is accepted' 'the screenshot press failed'
    $png = $null
    for ($i = 0; $i -lt 80 -and -not $png; $i++) { Start-Sleep -Milliseconds 100; $png = Get-ChildItem $desktop -Filter 'SnapEye *.png' -ErrorAction SilentlyContinue | Where-Object { $_.Length -gt 1000 } | Select-Object -First 1 }
    Check ($null -ne $png) 'and the picture is saved' 'no picture was saved'
    # The countdown (set to 3 seconds in the settings above): nothing is captured before it has run out.
    if ($png) {
        $waited = ($png.CreationTimeUtc - $pressedAt).TotalSeconds
        Write-Host ("    picture appeared {0:N2} s after the press" -f $waited)
        Check (($waited -ge 2.9) -and ($waited -le 9)) 'the 3 second countdown held the capture back (and no longer)' ("the capture came {0:N2} s after the press; a 3 second countdown means between 2.9 and 9" -f $waited)
    }
    Check ((Req POST '/api/press' $auth '{"id":"record"}').StatusCode -eq 200) 'pressing "Start recording" is accepted' 'the record press failed'
    Start-Sleep -Seconds 3
    try { $st = (Req GET '/api/state' $auth).Content | ConvertFrom-Json }
    catch {
        # The app stopped answering: say whether it is still running and what it last wrote.
        Write-Host ("app process: " + $(if ($p.HasExited) { "exited with code $($p.ExitCode)" } else { 'still running' }))
        Write-Host '--- app.log'; Get-Content (Join-Path $data 'app.log') -ErrorAction SilentlyContinue | Select-Object -Last 60 | Write-Host
        Write-Host '--- stderr'; Get-Content $errLog -ErrorAction SilentlyContinue | Select-Object -Last 60 | Write-Host
        Write-Host '--- application errors'; Get-WinEvent -FilterHashtable @{ LogName = 'Application'; Level = 2; StartTime = (Get-Date).AddMinutes(-3) } -MaxEvents 5 -ErrorAction SilentlyContinue | ForEach-Object { $_.Message.Substring(0, [Math]::Min(500, $_.Message.Length)) } | Write-Host
        throw
    }
    Check ($st.live -and $st.status -like 'Recording*') "the page shows it is recording ($($st.status))" "the page did not show recording: $($st | ConvertTo-Json -Compress)"
    Check ((Req POST '/api/press' $auth '{"id":"record"}').StatusCode -eq 200) 'pressing "Stop recording" is accepted' 'the stop press failed'
    $mp4 = $null
    for ($i = 0; $i -lt 80 -and -not $mp4; $i++) { Start-Sleep -Milliseconds 250; $mp4 = Get-ChildItem $desktop -Filter 'SnapEye *.mp4' -ErrorAction SilentlyContinue | Where-Object { $_.Length -gt 1000 } | Select-Object -First 1 }
    Check ($null -ne $mp4) 'and the recording is saved' 'no recording was saved'
    # ---- the replay buffer (kept 6 seconds), saved from the phone and from its shortcut
    # (it rested during the recording and starts filling again when the recording is saved)
    Start-Sleep -Seconds 9
    function Wait-NewMp4($known) { for ($i = 0; $i -lt 160; $i++) { Start-Sleep -Milliseconds 250; $f = Get-ChildItem $desktop -Filter 'SnapEye *.mp4' -ErrorAction SilentlyContinue | Where-Object { $known -notcontains $_.Name -and $_.Length -gt 1000 } | Select-Object -First 1; if ($f) { Start-Sleep -Seconds 1; return $f } }; return $null }
    $known = @(Get-ChildItem $desktop -Filter 'SnapEye *.mp4' -ErrorAction SilentlyContinue | ForEach-Object Name)
    $st = (Req GET '/api/state' $auth).Content | ConvertFrom-Json
    Check (($st.controls | Where-Object id -eq 'replay').label -like 'Save the last 6 seconds') 'the phone page offers "Save the last 6 seconds"' "the replay button is missing or mislabelled: $($st | ConvertTo-Json -Compress)"
    Check ((Req POST '/api/press' $auth '{"id":"replay"}').StatusCode -eq 200) 'pressing the replay button is accepted' 'the replay press failed'
    $rp = Wait-NewMp4 $known
    Check ($null -ne $rp) 'and the replay is saved' 'no replay file was saved from the phone'
    if (-not $rp) { Write-Host '--- app.log (no replay from the phone)'; Get-Content (Join-Path $data 'app.log') -ErrorAction SilentlyContinue | Select-Object -Last 60 | Write-Host }
    if ($rp) {
        Copy-Item $rp.FullName "$OutDir/app-replay-phone.mp4"
        $pr = (& $probe $rp.FullName '--fps' '60' '--min-length' '6' '--max-length' '8.5' 2>&1 | Out-String).Trim()
        $pr -split "`r?`n" | ForEach-Object { Write-Host "    $_" }
        Check ($LASTEXITCODE -eq 0) 'the phone replay is about 6 seconds and decodes' 'the phone replay failed its checks'
        $known += $rp.Name
    }
    Start-Sleep -Seconds 2
    & $synth key ctrl+shift+7
    $rp2 = Wait-NewMp4 $known
    Check ($null -ne $rp2) 'Ctrl+Shift+7 saves the replay' 'the replay shortcut saved nothing'
    if (-not $rp2) { Write-Host '--- app.log (the replay shortcut saved nothing)'; Get-Content (Join-Path $data 'app.log') -ErrorAction SilentlyContinue | Select-Object -Last 60 | Write-Host }
    if ($rp2) {
        Copy-Item $rp2.FullName "$OutDir/app-replay-hotkey.mp4"
        $pr = (& $probe $rp2.FullName '--fps' '60' '--min-length' '6' '--max-length' '8.5' 2>&1 | Out-String).Trim()
        $pr -split "`r?`n" | ForEach-Object { Write-Host "    $_" }
        Check ($LASTEXITCODE -eq 0) 'the shortcut replay is about 6 seconds and decodes' 'the shortcut replay failed its checks'
    }
    # ---- Studio mode: idle until opened, then the real engine behind the Studio window and the paired phone
    function Phone([string]$json) { $r = Req POST '/api/studio' $auth $json; if ($r.StatusCode -in 200, 422) { $r.Content | ConvertFrom-Json } else { $null } }  # 422 is a refusal in plain words: still a reply
    # The same request from the Studio window on the computer, which may do everything.
    function Studio([string]$json) {
        $out = Invoke-StudioPage "window.__TAURI__.core.invoke('studio_dispatch', { request: $json }).then(function (r) { return JSON.stringify(r) }, function (e) { return JSON.stringify({ ok: false, error: String(e) }) })"
        if ($out) { $out | ConvertFrom-Json } else { $null }
    }
    Check ((Find 'SnapEye Studio') -eq [IntPtr]::Zero) 'quick mode has no Studio window' 'a Studio window is open before it was asked for'
    $idle = Phone '{"op":"state"}'
    Check ($null -ne $idle -and -not $idle.ok -and $idle.error -like '*isn''t open*') 'the Studio engine has not started: the remote is told to open Studio first' "the engine answered before Studio was opened: $($idle | ConvertTo-Json -Compress)"
    Start-Process $app -ArgumentList '--studio' | Out-Null
    $studio = Wait-Window 'SnapEye Studio' 30
    Check ($studio -ne [IntPtr]::Zero) '--studio opens the Studio window' 'SnapEye.exe --studio opened no Studio window'
    if ($studio -ne [IntPtr]::Zero) {
        # the web view paints a moment after the window opens: look for up to 30 s
        $seen = @{}
        for ($try = 0; $try -lt 10 -and $seen.Count -le 25; $try++) {
            Start-Sleep -Seconds 3
            Snap $studio 'app-studio'
            $seen = @{}
            try { $bmp = [System.Drawing.Bitmap]::new("$OutDir/app-studio.png"); for ($x = 0; $x -lt $bmp.Width; $x += 17) { for ($y = 0; $y -lt $bmp.Height; $y += 17) { $seen[$bmp.GetPixel($x, $y).ToArgb()] = 1 } }; $bmp.Dispose() } catch { }
        }
        Check ($seen.Count -gt 25) "the Studio window shows its interface ($($seen.Count) distinct colours)" "the Studio window is blank ($($seen.Count) colours after 30 s)"
        if ($seen.Count -le 25) { Write-Host '--- the Studio page, asked through the web view debugger'; Show-WebViewDiagnostics }
        if ($seen.Count -le 25) { Write-Host '--- app.log (the Studio window looks blank)'; Get-Content (Join-Path $data 'app.log') -ErrorAction SilentlyContinue | Select-Object -Last 60 | Write-Host }
        $s0 = Phone '{"op":"state"}'
        Check ($null -ne $s0 -and $s0.ok -and $s0.state.preview.program -eq 'wide' -and $s0.state.preview.preview -eq 'closeup') 'the engine started when Studio opened: Wide on program, Close-up on preview' "unexpected Studio state: $($s0 | ConvertTo-Json -Compress -Depth 6)"
        $s1 = Phone '{"op":"press","id":"take"}'
        Check ($s1.ok -and $s1.state.preview.program -eq 'closeup') 'Take from the phone switches the program' "take gave $($s1 | ConvertTo-Json -Compress -Depth 6)"
        # What sets up the computer is the computer's alone: the phone is refused each of these.
        foreach ($body in @(
                '{"op":"press","id":"phone_offer"}',
                '{"op":"press","id":"phone_close"}',
                '{"op":"press","id":"edit_export","arg":"edl"}',
                '{"op":"press","id":"media_import","arg":{"path":"C:\\clip.mp4"}}',
                '{"op":"press","id":"keys_set","arg":{"bindings":[]}}',
                '{"op":"press","id":"standby_heard","arg":{"phrase":"studio cut the feed","confidence":0.95}}')) {
            $no = Req POST '/api/studio' $auth $body
            $what = ($body | ConvertFrom-Json).id
            Check ($no.StatusCode -eq 422 -and ($no.Content | ConvertFrom-Json).code -eq 'computer_only') "the phone may not use $what" "$what from the phone gave $($no.StatusCode): $($no.Content)"
        }
        $s2 = Studio '{"op":"set_option","id":"transition","value":"cut"}'
        Check ($s2.ok -and (($s2.state.options | Where-Object id -eq 'transition').value -eq 'cut')) 'a transition option can be changed' 'set_option did not change the transition'
        $s3 = Studio '{"op":"press","id":"auto"}'
        Check ($s3.ok -and $s3.state.preview.auto.on) 'the auto-director can be switched on' 'auto did not turn on'
        $s4 = Studio '{"op":"press","id":"nonsense"}'
        Check ($s4.ok -eq $false -and $s4.error) 'an unknown control is refused in plain words' 'an unknown Studio control was accepted'
        # the real engine behind the page: video (a software adapter on the runner), chroma, mixer
        Check ($s0.state.preview.video -and $s0.state.preview.video.adapter) "Studio runs the video engine ($($s0.state.preview.video.adapter), software: $($s0.state.preview.video.software))" "no video engine in the Studio state: $($s0.state.preview | ConvertTo-Json -Compress)"
        $c1 = Studio '{"op":"press","id":"chroma_on","arg":{"scene":"closeup","index":0}}'
        $layer = $c1.state.items | Where-Object { $_.kind -eq 'layer' -and $_.scene -eq 'closeup' } | Select-Object -First 1
        Check ($c1.ok -and $layer.chroma.on) 'the chroma key turns on for a layer' "chroma_on gave $($c1 | ConvertTo-Json -Compress -Depth 8)"
        $c2 = Studio '{"op":"press","id":"chroma_set","arg":{"scene":"closeup","index":0,"patch":{"similarity":0.3,"despill":0.9}}}'
        $layer = $c2.state.items | Where-Object { $_.kind -eq 'layer' -and $_.scene -eq 'closeup' } | Select-Object -First 1
        Check ($c2.ok -and [math]::Abs($layer.chroma.similarity - 0.3) -lt 0.001 -and [math]::Abs($layer.chroma.despill - 0.9) -lt 0.001) 'chroma tolerance and despill change' "chroma_set gave $($c2 | ConvertTo-Json -Compress -Depth 8)"
        $m1 = Studio '{"op":"set_option","id":"gain:mic1","value":-12}'
        Check ($m1.ok -and (($m1.state.options | Where-Object id -eq 'gain:mic1').value -eq -12)) 'a mixer fader moves in the real mixer' "set_option gain gave $($m1 | ConvertTo-Json -Compress -Depth 6)"
        $m2 = Studio '{"op":"press","id":"mute:mic1"}'
        Check ($m2.ok -and (($m2.state.items | Where-Object id -eq 'mic1').mute)) 'mute silences a channel' 'mute did not take'
        $k1 = Studio '{"op":"press","id":"captions_on","arg":true}'
        $k2 = Studio '{"op":"press","id":"caption_say","arg":"Welcome everyone"}'
        $cap = $k2.state.items | Where-Object kind -eq 'captions' | Select-Object -First 1
        Check ($k1.ok -and $k2.ok -and $cap.enabled -and $cap.cues.Count -eq 1 -and $cap.cues[0].text -eq 'Welcome everyone') 'captions turn on and a rehearsal line is captioned' "captions gave $($k2 | ConvertTo-Json -Compress -Depth 8)"
        $k3 = Studio '{"op":"press","id":"caption_position","arg":"top"}'
        Check ($k3.ok -and (($k3.state.items | Where-Object kind -eq 'captions').position -eq 'top')) 'caption position changes' 'caption position did not change'
        $v1 = Studio '{"op":"press","id":"standby_heard","arg":{"phrase":"studio cut the feed","confidence":0.95}}'
        Check ($v1.ok -and $v1.state.preview.voice.pending) 'a heard standby phrase opens the confirm window in the real autopilot' "standby_heard gave $($v1 | ConvertTo-Json -Compress -Depth 8)"
        [void](Studio '{"op":"press","id":"voice_cancel"}')
        # Autopilot (slides that follow singers and speakers): refused until slides are loaded, loads from the user's own text, listens only while armed
        $f0 = Studio '{"op":"press","id":"follow_arm","arg":true}'
        Check ($f0 -and -not $f0.ok -and $f0.error -like '*slides*') 'autopilot refuses to arm with no slides, in words' "arming gave $($f0 | ConvertTo-Json -Compress -Depth 5)"
        $f1 = Studio '{"op":"press","id":"follow_load","arg":{"mode":"songs","slides":[{"id":"s1","group":"v1","lines":["Twinkle twinkle how I wonder what you are"]},{"id":"s2","group":"v1","lines":["How I wonder what you are"]}]}}'
        $fi = $f1.state.items | Where-Object kind -eq 'follow' | Select-Object -First 1
        Check ($f1.ok -and $fi.loaded -and $fi.total -eq 2) 'autopilot loads the slides it is given' "load gave $($f1 | ConvertTo-Json -Compress -Depth 6)"
        $f2 = Studio '{"op":"press","id":"follow_sensitivity","arg":0.8}'
        $fi2 = $f2.state.items | Where-Object kind -eq 'follow' | Select-Object -First 1
        Check ($f2.ok -and [math]::Abs($fi2.sensitivity - 0.8) -lt 0.01) 'the autopilot sensitivity is set' "sensitivity gave $($f2 | ConvertTo-Json -Compress -Depth 6)"
        $f3 = Studio '{"op":"press","id":"follow_arm","arg":true}'
        $fi3 = $f3.state.items | Where-Object kind -eq 'follow' | Select-Object -First 1
        Check (($f3.ok -and $fi3.state -eq 'armed') -or ($f3 -and -not $f3.ok -and $f3.error -like '*model*')) 'arming listens, or says a speech model is needed' "arm gave $($f3 | ConvertTo-Json -Compress -Depth 6)"
        $f4 = Studio '{"op":"press","id":"follow_arm","arg":false}'
        $fi4 = $f4.state.items | Where-Object kind -eq 'follow' | Select-Object -First 1
        Check ($f4.ok -and $fi4.state -eq 'off' -and -not $fi4.listening) 'disarming stops listening' "disarm gave $($f4 | ConvertTo-Json -Compress -Depth 6)"
        # A phone as a camera: pairing makes a code, a bad answer is refused, closing returns to unpaired
        $ph0 = Studio '{"op":"press","id":"phone_offer"}'
        $pi0 = $ph0.state.items | Where-Object kind -eq 'phone' | Select-Object -First 1
        Check ($ph0.ok -and $pi0.state -eq 'waiting' -and $pi0.offerCode.Length -gt 20) 'pairing a phone makes a code to give it' "offer gave $($ph0 | ConvertTo-Json -Compress -Depth 5)"
        $ph1 = Studio '{"op":"press","id":"phone_answer","arg":{"code":"nonsense"}}'
        Check ($ph1 -and -not $ph1.ok) 'a wrong answer code is refused' "answer gave $($ph1 | ConvertTo-Json -Compress -Depth 4)"
        $ph2 = Studio '{"op":"press","id":"phone_close"}'
        $pi2 = $ph2.state.items | Where-Object kind -eq 'phone' | Select-Object -First 1
        Check ($ph2.ok -and $pi2.state -eq 'idle') 'closing the pairing returns to unpaired' "close gave $($ph2 | ConvertTo-Json -Compress -Depth 5)"
        # Media clips: a missing file and a file that is not media are refused in words (the full import needs ffprobe)
        $md0 = Studio '{"op":"press","id":"media_import","arg":{"path":"C:\\no\\such\\clip.mp4"}}'
        Check ($md0 -and -not $md0.ok -and $md0.error -like '*no file*') 'importing a file that is not there is refused in words' "import gave $($md0 | ConvertTo-Json -Compress -Depth 4)"
        $txt = Join-Path $env:RUNNER_TEMP 'not-media.txt'; Set-Content $txt 'hello'
        $md1 = Studio ('{"op":"press","id":"media_import","arg":{"path":' + ($txt | ConvertTo-Json) + '}}')
        Check ($md1 -and -not $md1.ok -and ($md1.error -like "*isn't a video*" -or $md1.error -like '*ffprobe*')) 'importing a text file is refused in words' "import gave $($md1 | ConvertTo-Json -Compress -Depth 4)"
        # The file window: the command exists and answers (the test hook stands in for a person choosing)
        try {
            $pick = Invoke-StudioPage "window.__TAURI__.core.invoke('studio_pick_file', { kind: 'image', multiple: false }).then(function (p) { return JSON.stringify(p) }, function (e) { return 'error: ' + e })"
            Check ([bool]($pick -eq '[]')) 'the file window command is there and a cancel gives no file' "pick gave: $pick"
            $bad = Invoke-StudioPage "window.__TAURI__.core.invoke('studio_pick_file', { kind: 'secrets', multiple: false }).then(function (p) { return 'ok' }, function (e) { return String(e) })"
            Check ([bool]($bad -like "*not something Studio can ask for*")) 'asking the file window for something it does not offer is refused in words' "bad kind gave: $bad"
        } catch {
            Check $false 'the file window command can be called from the Studio page' "could not call it: $($_.Exception.Message)"
        }
        # Keyboard: the usual keys exist and an unbound key is harmless
        $k0 = Studio '{"op":"state"}'
        $ki = $k0.state.items | Where-Object kind -eq 'keys' | Select-Object -First 1
        Check ($ki -and ($ki.bindings | Where-Object { $_.chord -eq 'Space' -and $_.press -eq 'take' })) 'the engine has the usual keyboard map (Space takes)' 'no key map in the Studio state'
        $k1 = Studio '{"op":"press","id":"keys_set","arg":{"bindings":[{"chord":"T","press":"take"},{"chord":"t","press":"cut"}]}}'
        Check ($k1 -and -not $k1.ok -and $k1.error -like '*twice*') 'a key bound twice is refused in words' "keys_set gave $($k1 | ConvertTo-Json -Compress -Depth 5)"
        [void](Studio '{"op":"press","id":"keys_reset"}')
        # Record from Studio writes real files: every camera, the program, the edit list and manifest
        Get-ChildItem $desktop -Directory -Filter 'SnapEye *' -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force
        $r1 = Studio '{"op":"press","id":"record"}'
        # Starting opens every file first ("Starting…"), then the clock starts: wait for it
        $recSeen = $null
        for ($try = 0; $try -lt 60 -and -not ($recSeen -and $recSeen.state.live); $try++) { Start-Sleep -Milliseconds 500; $recSeen = Studio '{"op":"state"}' }
        Check ($r1.ok -and $recSeen -and $recSeen.state.live) 'Record from Studio starts' "record gave $($r1 | ConvertTo-Json -Compress -Depth 6); state live: $($recSeen.state.live)"
        Start-Sleep -Seconds 3
        $r2 = Studio '{"op":"press","id":"record"}'
        Check ($r2.ok -and -not $r2.state.live -and $r2.state.status -like 'Saved*') "and stops with a saved message ($($r2.state.status))" "stop gave status [$($r2.state.status)] error [$($r2.error)] $($r2 | ConvertTo-Json -Compress -Depth 6)"
        Write-Host "    (info) after stopping: $($r2.state.status)"
        # The recording that just ended can be edited: cuts, titles, undo, export
        $ed0 = Studio '{"op":"state"}'
        $ei = $ed0.state.items | Where-Object kind -eq 'edit' | Select-Object -First 1
        Check ($ei -and $ei.editable -eq $true -and @($ei.events).Count -ge 1) 'after Stop the recording opens in the editor' "edit item: $($ei | ConvertTo-Json -Compress -Depth 4)"
        $ed1 = Studio '{"op":"press","id":"edit:move_cut","arg":{"index":0,"at":999999999999}}'
        Check ($ed1 -and -not $ed1.ok) 'an impossible edit is refused and changes nothing' "edit gave $($ed1 | ConvertTo-Json -Compress -Depth 4)"
        $ed2 = Studio '{"op":"press","id":"edit_export","arg":"edl"}'
        $ei2 = $ed2.state.items | Where-Object kind -eq 'edit' | Select-Object -First 1
        Check ($ed2.ok -and $ei2.exported.format -eq 'edl' -and $ei2.exported.text -like '*FCM*') 'the edited cut list exports as an EDL' "export gave $($ed2 | ConvertTo-Json -Compress -Depth 5)"
        $rdir = Get-ChildItem $desktop -Directory -Filter 'SnapEye *' -ErrorAction SilentlyContinue | Select-Object -First 1
        $mp4s = @(Get-ChildItem $rdir.FullName -Filter *.mp4 -ErrorAction SilentlyContinue | Where-Object Length -gt 1000)
        $sizes = (@(Get-ChildItem $rdir.FullName -ErrorAction SilentlyContinue) | ForEach-Object { "$($_.Name)=$($_.Length)" }) -join ', '
        Check ($rdir -and (Test-Path (Join-Path $rdir.FullName 'iso.json')) -and (Test-Path (Join-Path $rdir.FullName 'edit-list.json')) -and $mp4s.Count -ge 3) "the recording folder holds the manifest, the edit list and $($mp4s.Count) video files" "the recording folder is missing files: $($rdir.FullName) $sizes"
        if ($rdir) { Copy-Item $rdir.FullName "$OutDir/app-studio-recording" -Recurse -ErrorAction SilentlyContinue }
        Close-Window $studio
        Check ((Wait-NoWindow 'SnapEye Studio' 15)) 'closing Studio closes the window' 'the Studio window stayed'
        Start-Sleep -Seconds 1
        $gone = Phone '{"op":"state"}'
        Check ($null -ne $gone -and -not $gone.ok) 'and the engine is stopped again: the tray app is back to quick mode' 'the Studio engine kept running after the window closed'
    }
    $lan = Get-NetIPAddress -AddressFamily IPv4 -ErrorAction SilentlyContinue | Where-Object { $_.IPAddress -notlike '127.*' -and $_.IPAddress -notlike '169.254.*' } | Select-Object -First 1
    if ($lan) {
        try { $x = Invoke-WebRequest "http://$($lan.IPAddress):7878/" -UseBasicParsing -SkipHttpErrorCheck -TimeoutSec 5; Write-Host "    (info) reachable on the network address $($lan.IPAddress): HTTP $($x.StatusCode)" }
        catch { Write-Host "    (info) not reachable on $($lan.IPAddress): $($_.Exception.Message)" }
    }
}
Get-Process SnapEye -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Seconds 2
Check ($null -eq (Get-NetTCPConnection -LocalPort 7878 -State Listen -ErrorAction SilentlyContinue)) 'and the port is released when the app quits' 'the port stayed open'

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
$studioLink = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\SnapEye Studio.lnk'
$lnk = (New-Object -ComObject WScript.Shell).CreateShortcut($studioLink)
Check ((Test-Path $studioLink) -and $lnk.Arguments -eq '--studio' -and $lnk.TargetPath -like '*Programs\SnapEye\SnapEye.exe') 'there is a Start menu shortcut that opens Studio (SnapEye Studio, --studio)' "the Studio shortcut is missing or wrong: $($lnk.TargetPath) $($lnk.Arguments)"
Check ((Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run').SnapEye -like '*Programs\SnapEye\SnapEye.exe*--background*') 'it starts with Windows' 'no start-with-Windows entry'
& "$dirI\snapeye-cli.exe" --version
# The installed copy runs, and uninstalling stops it.
$inst = Start-Process "$dirI\SnapEye.exe" -ArgumentList '--background' -PassThru
Start-Sleep -Seconds 6
Check (-not $inst.HasExited) 'the installed copy runs' 'the installed copy exited'
(Start-Process "$dirI\SnapEye.exe" -ArgumentList '--uninstall', '--quiet' -PassThru).WaitForExit(60000) | Out-Null
Start-Sleep -Seconds 9
Check ((Running).Count -eq 0) 'uninstalling stopped the running copy' 'SnapEye is still running after uninstall'
$left = @(Get-ChildItem $dirI -ErrorAction SilentlyContinue)
Check ($left.Count -eq 0) 'the files are gone' "files were left behind: $($left.Name -join ', ')"
Check (-not (Test-Path $unKey)) 'the Settings > Apps entry is gone' 'the Settings > Apps entry is still there'
Check (-not ((Get-ItemProperty HKCU:\Environment).Path -like "*Programs\SnapEye*")) 'the PATH entry is gone' 'the PATH entry is still there'
Check (-not (Test-Path $link)) 'the Start menu shortcut is gone' 'the Start menu shortcut is still there'
Check (-not (Test-Path $studioLink)) 'the Studio shortcut is gone' 'the Studio shortcut is still there'
Check (-not (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run').SnapEye) 'the start-with-Windows entry is gone' 'the start-with-Windows entry is still there'
Finish
