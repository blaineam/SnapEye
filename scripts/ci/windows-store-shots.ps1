# Real captures of the Windows app for the Microsoft Store listing: the area picker with its size readout,
# the toolbar, the markup editor, Settings, and Studio (program and source strip, a four-camera layout with a lower
# third, the audio mixer, the rundown). The app is the real one, on a 1920x1080 desktop with a picture as its
# wallpaper and demo content; nothing is drawn by hand. scripts/store-art/windows.py frames them with headlines.
#   ./scripts/ci/windows-store-shots.ps1 -Dir target/debug -OutDir store-shots/raw
# -Lang de captures the tray app (Settings, area picker, toolbar, markup) in that language; without it,
# English and the Studio shots in every language.
param([Parameter(Mandatory = $true)][string]$Dir, [string]$OutDir = 'store-shots/raw', [string]$Lang = '')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'windows-test-lib.ps1')
$app = Join-Path $Dir 'SnapEye.exe'; $cli = Join-Path $Dir 'snapeye-cli.exe'; $synth = Join-Path $Dir 'synth.exe'
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path $OutDir).Path
$desktop = [Environment]::GetFolderPath('Desktop')
$data = Join-Path $env:RUNNER_TEMP 'store-data'
Remove-Item $data -Recurse -Force -ErrorAction SilentlyContinue
$env:SNAPEYE_DATA_DIR = $data
$env:SNAPEYE_LANG = $Lang
$env:SNAPEYE_TEST_PLAN = 'active'  # the store pictures show Studio with its plan
$env:SNAPEYE_HIDE_SAMPLE_MARKS = '1'
$env:SNAPEYE_DEMO_STUDIO = '1'    # the store pictures show the sample studio: it is only ever loaded when asked for
$sfx = if ($Lang) { ".$Lang" } else { '' }
# Window titles are translated: look them up in the app's own table.
$words = if ($Lang) { Get-Content (Join-Path $PSScriptRoot "../../crates/snapeye-app/ui/studio/i18n/$Lang.json") -Raw -Encoding utf8 | ConvertFrom-Json -AsHashtable } else { @{} }
function T([string]$en) { if ($words.ContainsKey($en)) { return $words[$en] } return $en }
# Studio is run in dim rooms: capture in the system's dark theme.
Set-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize' -Name AppsUseLightTheme -Value 0 -Type DWord -Force
$env:SNAPEYE_NO_DIALOG = '1'
$env:SNAPEYE_PICK_FILE = ''
$ready = Join-Path $env:RUNNER_TEMP 'store-pick.ready'
$env:SNAPEYE_PICK_READY_FILE = $ready
$env:SNAPEYE_WEBVIEW_DEBUG_PORT = '9222'
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9222'
Get-Process msedgewebview2 -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
$env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $env:RUNNER_TEMP ('webview-' + [guid]::NewGuid().ToString('N'))

Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Text; using System.Collections.Generic;
public static class Win {
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern bool SystemParametersInfoW(uint action, uint param, string value, uint flags);
}
public static class WinList {
    delegate bool Cb(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumWindows(Cb cb, IntPtr l);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [StructLayout(LayoutKind.Sequential)] struct Rect { public int L, T, R, B; }
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out Rect r);
    public static string Center(long h) { Rect r; GetWindowRect((IntPtr)h, out r); return ((r.L + r.R) / 2) + " " + ((r.T + r.B) / 2); }
    public static string Bounds(long h) { Rect r; GetWindowRect((IntPtr)h, out r); return r.L + " " + r.T + " " + r.R + " " + r.B; }
    [DllImport("user32.dll")] static extern bool MoveWindow(IntPtr h, int x, int y, int w, int ht, bool repaint);
    public static bool Resize(long h, int w, int ht) { return MoveWindow((IntPtr)h, (1920 - w) / 2, 20, w, ht, true); }
    public static long Find(string title) {
        long found = 0;
        EnumWindows((h, l) => { var s = new StringBuilder(256); GetWindowTextW(h, s, 256); if (s.ToString() == title && IsWindowVisible(h)) { found = (long)h; return false; } return true; }, IntPtr.Zero);
        return found;
    }
}
'@
function Find([string]$title) { return [IntPtr][WinList]::Find($title) }
function Wait-Window([string]$title, [int]$seconds = 30) {
    for ($i = 0; $i -lt $seconds * 4; $i++) { $h = Find $title; if ($h -ne [IntPtr]::Zero) { return $h }; Start-Sleep -Milliseconds 250 }
    return [IntPtr]::Zero
}
function Wait-NoWindow([string]$title, [int]$seconds = 15) {
    for ($i = 0; $i -lt $seconds * 4; $i++) { if ((Find $title) -eq [IntPtr]::Zero) { return $true }; Start-Sleep -Milliseconds 250 }
    return $false
}
function Close-Window([IntPtr]$h) { [void][Win]::PostMessageW($h, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) }
function Snap([IntPtr]$h, [string]$name) { & $cli shot --window ([int64]$h) -o "$OutDir/$name.png" 2>&1 | Out-Null; Test-Path "$OutDir/$name.png" }
function Screen([string]$name) { & $cli shot -o "$OutDir/$name.png" 2>&1 | Out-Null; Test-Path "$OutDir/$name.png" }
# How many distinct colours a picture has on a coarse grid: a blank or half-painted window has few.
function Colours([string]$path) {
    $seen = @{}
    try { $b = [System.Drawing.Bitmap]::new($path); for ($x = 0; $x -lt $b.Width; $x += 13) { for ($y = 0; $y -lt $b.Height; $y += 13) { $seen[$b.GetPixel($x, $y).ToArgb()] = 1 } }; $b.Dispose() } catch {}
    return $seen.Count
}
$made = New-Object System.Collections.ArrayList
function Shot([string]$name, [scriptblock]$take) {
    try { if (& $take) { [void]$made.Add($name); Write-Host "shot  $name ($(Colours "$OutDir/$name.png") colours)" } else { Fail "no picture for $name" } }
    catch { Fail "$name failed: $($_.Exception.Message)" }
}

# ---- demo content: a picture for the wallpaper and for markup (a landscape and a small profile card; no text anywhere)
function New-Scene([int]$w, [int]$h, [string]$path, [bool]$card) {
    $bmp = [System.Drawing.Bitmap]::new($w, $h); $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'
    $sky = [System.Drawing.Drawing2D.LinearGradientBrush]::new([System.Drawing.Point]::new(0, 0), [System.Drawing.Point]::new(0, $h), [System.Drawing.Color]::FromArgb(24, 36, 84), [System.Drawing.Color]::FromArgb(236, 138, 156))
    $g.FillRectangle($sky, 0, 0, $w, $h)
    $g.FillEllipse([System.Drawing.SolidBrush]::new([System.Drawing.Color]::FromArgb(250, 232, 236)), [int]($w * 0.68), [int]($h * 0.2), [int]($h * 0.2), [int]($h * 0.2))
    $layers = @(@(0.58, 14, 70, 120), @(0.68, 12, 40, 100), @(0.78, 10, 22, 76))
    $i = 0
    foreach ($l in $layers) {
        $pts = New-Object System.Collections.ArrayList
        [void]$pts.Add([System.Drawing.PointF]::new(0, $h));
        for ($x = 0; $x -le $w; $x += [int]($w / 40)) { [void]$pts.Add([System.Drawing.PointF]::new($x, [float]($h * $l[0] + [math]::Sin($x / ($w / (5 + 2 * $i)) + $i * 2) * $h * 0.05))) }
        [void]$pts.Add([System.Drawing.PointF]::new($w, $h))
        $g.FillPolygon([System.Drawing.SolidBrush]::new([System.Drawing.Color]::FromArgb($l[2], 60 + $l[3] / 2, $l[3] + 30)), $pts.ToArray())
        $i++
    }
    if ($card) {
        $x0 = [int]($w * 0.07); $y0 = [int]($h * 0.12); $cw = [int]($w * 0.36); $ch = [int]($h * 0.36)
        $g.FillRectangle([System.Drawing.SolidBrush]::new([System.Drawing.Color]::FromArgb(235, 247, 250, 252)), $x0, $y0, $cw, $ch)
        $g.FillEllipse([System.Drawing.SolidBrush]::new([System.Drawing.Color]::FromArgb(23, 128, 130)), $x0 + 24, $y0 + 24, 64, 64)
        $bar = [System.Drawing.SolidBrush]::new([System.Drawing.Color]::FromArgb(70, 84, 112))
        foreach ($k in 0..3) { $g.FillRectangle($bar, $x0 + 110, $y0 + 30 + $k * 22, [int]($cw * (0.5 - $k * 0.06)), 10) }
        foreach ($k in 0..2) { $g.FillRectangle([System.Drawing.SolidBrush]::new([System.Drawing.Color]::FromArgb(150, 160, 180)), $x0 + 24, $y0 + 112 + $k * 26, [int]($cw * (0.82 - $k * 0.14)), 12) }
    }
    $g.Dispose(); $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
}
$wall = Join-Path $OutDir 'demo-wallpaper.png'; New-Scene 1920 1080 $wall $true
$mkSrc = Join-Path $OutDir 'demo-markup.png'; New-Scene 1100 700 $mkSrc $true
[void][Win]::SystemParametersInfoW(20, 0, $wall, 3)   # SPI_SETDESKWALLPAPER, saved and broadcast
# A borderless full-screen window with the same picture covers the runner's own desktop (its icons, taskbar,
# terminal windows and "Test Mode" mark) for the shots of the whole screen; the app's own windows open above it.
$coverScript = Join-Path $env:RUNNER_TEMP 'store-cover.ps1'
@'
param($img)
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$f = New-Object System.Windows.Forms.Form
$f.FormBorderStyle = 'None'; $f.StartPosition = 'Manual'; $f.ShowInTaskbar = $false; $f.TopMost = $true
$f.Bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$f.BackgroundImage = [System.Drawing.Image]::FromFile($img); $f.BackgroundImageLayout = 'Stretch'
[System.Windows.Forms.Application]::Run($f)
'@ | Set-Content $coverScript
$script:cover = $null
function Show-Cover { $script:cover = Start-Process (Join-Path $PSHOME 'pwsh.exe') -ArgumentList '-NoProfile', '-File', $coverScript, $wall -PassThru; Start-Sleep -Seconds 4 }
function Hide-Cover { if ($script:cover -and -not $script:cover.HasExited) { $script:cover | Stop-Process -Force }; Start-Sleep -Milliseconds 800 }
(New-Object -ComObject Shell.Application).MinimizeAll()
Start-Sleep -Seconds 1

# ---- first run: Settings
$p = Start-Process $app -PassThru
$settings = Wait-Window (T 'SnapEye Settings') 60
Check ($settings -ne [IntPtr]::Zero) 'the first run opens Settings' 'Settings did not open'
if ($settings -ne [IntPtr]::Zero) {
    Start-Sleep -Seconds 4
    Shot "settings$sfx" { Snap $settings "settings$sfx" }
    Close-Window $settings; [void](Wait-NoWindow (T 'SnapEye Settings'))
}
Start-Sleep -Seconds 2

# ---- the area picker, mid-drag, with its size readout
Show-Cover
Remove-Item $ready -ErrorAction SilentlyContinue
& $synth key ctrl+shift+4
for ($i = 0; $i -lt 120 -and -not (Test-Path $ready); $i++) { Start-Sleep -Milliseconds 250 }
Start-Sleep -Milliseconds 600
& $synth drag 100 96 900 570 hold
Start-Sleep -Milliseconds 900
Shot "region$sfx" { Screen "region$sfx" }
& $synth up
Start-Sleep -Seconds 3
$t = Find 'SnapEye'; if ($t -ne [IntPtr]::Zero) { Close-Window $t }

# ---- the toolbar: screenshot, window, area, record
& $synth key ctrl+shift+5
$bar = Wait-Window (T 'SnapEye Toolbar') 20
Check ($bar -ne [IntPtr]::Zero) 'Ctrl+Shift+5 opens the toolbar' 'the toolbar did not open'
Start-Sleep -Seconds 3
Shot "toolbar$sfx" { Screen "toolbar$sfx" }
if ($bar -ne [IntPtr]::Zero) { Close-Window $bar }
Start-Sleep -Seconds 1
Hide-Cover
# ---- markup: an arrow, a box and a hidden patch on the picture
Start-Process $app -ArgumentList '--markup', "`"$mkSrc`"" | Out-Null
$mk = Wait-Window (T 'SnapEye Markup') 30
Check ($mk -ne [IntPtr]::Zero) 'the markup editor opens' 'the markup editor did not open'
if ($mk -ne [IntPtr]::Zero) {
    Start-Sleep -Seconds 3
    $b = [WinList]::Bounds([int64]$mk) -split ' '; $L = [int]$b[0]; $T = [int]$b[1]
    & $synth click ($L + 600) ($T + 450); Start-Sleep -Milliseconds 400
    # Tool buttons by their place in the window (arrow, box, hide), the picture by where it sits in the window.
    function Tool([int]$x) { & $synth click ($L + $x) ($T + 61); Start-Sleep -Milliseconds 300 }
    Tool 82;  & $synth drag ($L + 765) ($T + 235) ($L + 915) ($T + 385); Start-Sleep -Milliseconds 400
    Tool 41;  & $synth drag ($L + 1010) ($T + 470) ($L + 925) ($T + 395); Start-Sleep -Milliseconds 400
    Tool 242; & $synth drag ($L + 250) ($T + 218) ($L + 485) ($T + 372); Start-Sleep -Milliseconds 700
    Shot "markup$sfx" { Snap $mk "markup$sfx" }
    & $synth key ctrl+s; [void](Wait-NoWindow (T 'SnapEye Markup') 15)
    $t = Find 'SnapEye'; if ($t -ne [IntPtr]::Zero) { Close-Window $t }
}

if ($Lang) {
    Get-Process SnapEye -ErrorAction SilentlyContinue | Stop-Process -Force
    Check ($made.Count -ge 4) "$($made.Count) real captures in $Lang" "only $($made.Count) real captures in $Lang"
    Finish
}

# ---- Studio
Start-Process $app -ArgumentList '--studio' | Out-Null
$studio = Wait-Window 'SnapEye Studio' 40
Check ($studio -ne [IntPtr]::Zero) 'Studio opens' 'Studio did not open'
function Invoke-StudioPage([string]$expr) {
    $pg = $null
    for ($try = 0; $try -lt 40 -and -not $pg; $try++) {
        try { $pages = Invoke-RestMethod 'http://127.0.0.1:9222/json' -TimeoutSec 5; $pg = @($pages | Where-Object { $_.url -like '*studio*' })[0] } catch {}
        if (-not $pg) { Start-Sleep -Milliseconds 500 }
    }
    if (-not $pg) { throw 'the Studio page is not reachable through the web view debugger' }
    $ws = [System.Net.WebSockets.ClientWebSocket]::new()
    $ws.ConnectAsync([Uri]$pg.webSocketDebuggerUrl, [Threading.CancellationToken]::None).GetAwaiter().GetResult()
    $msg = (@{ id = 1; method = 'Runtime.evaluate'; params = @{ expression = $expr; awaitPromise = $true; returnByValue = $true } } | ConvertTo-Json -Depth 5 -Compress)
    $bytes = [Text.Encoding]::UTF8.GetBytes($msg)
    $ws.SendAsync([ArraySegment[byte]]::new($bytes), 'Text', $true, [Threading.CancellationToken]::None).GetAwaiter().GetResult()
    $buf = New-Object byte[] 262144
    $r = $ws.ReceiveAsync([ArraySegment[byte]]::new($buf), [Threading.CancellationToken]::None).GetAwaiter().GetResult()
    $ws.Dispose()
    $res = ([Text.Encoding]::UTF8.GetString($buf, 0, $r.Count) | ConvertFrom-Json).result
    if ($res.exceptionDetails) { throw "page error: $($res.exceptionDetails.text) $($res.exceptionDetails.exception.description)" }
    return [string](@($res.result.value) -join ' ')
}
function Studio-Press([string]$id, $arg = $null) {
    $req = @{ op = 'press'; id = $id }; if ($null -ne $arg) { $req.arg = $arg }
    $json = $req | ConvertTo-Json -Depth 8 -Compress
    $r = Invoke-StudioPage "window.__TAURI__.core.invoke('studio_dispatch', { request: $json }).then((x) => JSON.stringify({ ok: x.ok, error: x.error }))"
    Write-Host "    press $id -> $r"
}
function Panel([string]$id) {
    # Click the rail button until the panel is really open (a click during a re-draw can be lost).
    for ($try = 0; $try -lt 4; $try++) {
        $open = Invoke-StudioPage "(() => { const b = document.getElementById('studio-rail-$id'); if (!b) return 'missing'; if (b.getAttribute('aria-pressed') !== 'true') b.click(); return b.getAttribute('aria-pressed'); })()"
        Start-Sleep -Milliseconds 1200
        $now = Invoke-StudioPage "document.getElementById('studio-rail-$id').getAttribute('aria-pressed')"
        Write-Host "    panel $id -> $now"
        if ($now -eq 'true') { return }
    }
}
function Close-Panel { try { [void](Invoke-StudioPage "(document.getElementById('panel-close') || {click(){}}).click(); 'ok'") } catch {}; Start-Sleep -Milliseconds 600 }
# The window paints a moment after it opens; wait until it has an interface, not a blank page.
function Snap-Studio([string]$name) {
    for ($try = 0; $try -lt 12; $try++) { Start-Sleep -Seconds 2; [void](Snap $studio $name); if ((Colours "$OutDir/$name.png") -gt 40) { return $true } }
    return $false
}
# The app loads the sample studio into this new set-up itself; wait for it and for the engine's picture.
function Wait-Studio {
    for ($i = 0; $i -lt 120; $i++) {
        try { if ((Invoke-StudioPage "String(document.body.dataset.samples === 'ready' && !!document.querySelector('[data-testid=demo-samples]') && !!document.querySelector('img[data-live=program]')?.getAttribute('src'))") -eq 'true') { return $true } } catch {}
        Start-Sleep -Milliseconds 500
    }
    return $false
}
# A redraw makes new picture elements: wait until every one on screen has its picture again.
function Wait-Picture {
    for ($i = 0; $i -lt 40; $i++) {
        if ((Invoke-StudioPage "String([...document.querySelectorAll('#stage img[data-live=program]')].every((i) => i.complete && i.naturalWidth > 0))") -eq 'true') { Start-Sleep -Milliseconds 800; return }
        Start-Sleep -Milliseconds 250
    }
    Fail 'the program picture did not come back'
}
function Take-StudioShots([string]$suffix) {
    Check (Wait-Studio) "the sample studio is on screen with the program picture$suffix" "the sample studio did not appear$suffix"
    # The two-up with its name strap on air, the single camera waiting in preview.
    Studio-Press 'preview:demo-two-up'; Studio-Press 'cut'; Studio-Press 'overlay_show' @{ id = 'demo-name-strap' }
    Studio-Press 'preview:demo-single'
    Start-Sleep -Seconds 4
    Wait-Picture
    Shot "studio-program$suffix" { Snap-Studio "studio-program$suffix" }
    Studio-Press 'overlay_hide' @{ id = 'demo-name-strap' }
    Studio-Press 'preview:demo-screen'; Studio-Press 'cut'; Studio-Press 'preview:demo-pip'
    Start-Sleep -Seconds 4
    Wait-Picture
    Shot "studio-layout$suffix" { Snap-Studio "studio-layout$suffix" }
    Studio-Press 'preview:demo-two-up'; Studio-Press 'cut'
    Panel 'audio'
    Wait-Picture
    Shot "studio-audio$suffix" { Snap-Studio "studio-audio$suffix" }
    Close-Panel
    Panel 'rundown'
    Wait-Picture
    Shot "studio-rundown$suffix" { Snap-Studio "studio-rundown$suffix" }
    Close-Panel
}
if ($studio -ne [IntPtr]::Zero) {
    try {
        # a larger window gives the program more room (the desktop is 1920x1080)
        [void][WinList]::Resize([int64]$studio, 1680, 1000)
        Start-Sleep -Seconds 8
        Take-StudioShots ''
        # The title designer over the real program picture.
        Panel 'titles'
        [void](Invoke-StudioPage "(document.querySelector('#subtabs [data-tab=designer]') || {click(){}}).click(); 'ok'")
        Start-Sleep -Seconds 1
        # Adding a title from the list opens its editor, with the not-on-air preview over the picture.
        # The name strap's own editor when it is there, a new title otherwise. Clicks during a redraw can be lost, so ask again.
        $editing = 'no'
        for ($i = 0; $i -lt 20 -and $editing -ne 'yes'; $i++) {
            if ($i % 5 -eq 0) { [void](Invoke-StudioPage "(document.querySelector('[data-tedit=demo-name-strap]') || document.querySelector('[data-tedit]') || document.querySelector('[data-tadd-design]') || {click(){}}).click(); 'ok'") }
            Start-Sleep -Seconds 1
            $editing = Invoke-StudioPage "document.querySelector('[data-testid=title-editor]') ? 'yes' : 'no'"
        }
        Write-Host "    editor open: $editing"
        if ($editing -ne 'yes') { Write-Host (Invoke-StudioPage "document.getElementById('main').innerText.slice(0, 1500) + ' | tabs ' + [...document.querySelectorAll('#subtabs [data-tab]')].map((e) => e.dataset.tab).join()") }
        Start-Sleep -Seconds 3
        Shot 'studio-designer' { Snap-Studio 'studio-designer' }
        [void](Invoke-StudioPage "(document.querySelector('[data-testid=title-done]') || {click(){}}).click(); 'ok'")
        Start-Sleep -Seconds 1
        Close-Panel
        Studio-Press 'preview:demo-single'; Studio-Press 'cut'; Studio-Press 'preview:demo-two-up'
        Panel 'effects'
        [void](Invoke-StudioPage "(document.querySelector('#subtabs [data-tab=picture]') || {click(){}}).click(); 'ok'")
        # The sources' own pictures arrive one by one: wait for some, then frame one that has its picture.
        $have = '0'
        for ($i = 0; $i -lt 45 -and [int]$have -lt 3; $i++) { Start-Sleep -Seconds 1; $have = @(Invoke-StudioPage "String([...document.querySelectorAll('#main .fx-tile img')].filter((e) => e.getAttribute('src') && e.naturalWidth > 0).length)")[-1] }
        Write-Host "    source pictures: $have after $i s"
        Write-Host (Invoke-StudioPage "window.__TAURI__.core.invoke('studio_dispatch', { request: { op: 'state' } }).then((x) => JSON.stringify((x.state?.items || x.items || []).find((i) => i.kind === 'thumbnails') || Object.keys(x)).slice(0, 1200))")
        [void](Invoke-StudioPage "(([...document.querySelectorAll('#main .fx-tile')].find((t) => t.querySelector('img')?.getAttribute('src') && /guest/i.test(t.textContent)) || [...document.querySelectorAll('#main .fx-tile')].find((t) => t.querySelector('img')?.getAttribute('src'))) || {click(){}}).click(); 'ok'")
        Start-Sleep -Seconds 4
        Wait-Picture
        Write-Host (Invoke-StudioPage "[...document.querySelectorAll('#main button')].map((e) => e.textContent.trim() + ':' + (e.dataset.testid || '')).join(' | ').slice(0, 1500)")
        Shot 'studio-effects' { Snap-Studio 'studio-effects' }
        Close-Panel
        Panel 'titles'
        Start-Sleep -Seconds 2
        Shot 'studio-titles' { Snap-Studio 'studio-titles' }
        Close-Panel
    } catch { Fail "Studio shots: $($_.Exception.Message)" }
}
Get-Process SnapEye -ErrorAction SilentlyContinue | Stop-Process -Force

Write-Host "captured: $($made -join ', ')"
Check ($made.Count -ge 6) "$($made.Count) real captures" "only $($made.Count) real captures"
Finish
