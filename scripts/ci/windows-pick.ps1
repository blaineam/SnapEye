# Drives the on-screen picker with real (synthetic) mouse and key input and checks the answers.
param([Parameter(Mandatory = $true)][string]$Dir, [string]$OutDir = 'shots')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'windows-test-lib.ps1')
$snapeye = Join-Path $Dir 'snapeye-cli.exe'
$synth = Join-Path $Dir 'synth.exe'
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$displays = @(Get-Displays $snapeye)
$primary = $displays | Where-Object Primary | Select-Object -First 1
Write-Host "displays: $(($displays | ForEach-Object { "$($_.W)x$($_.H)@$($_.X),$($_.Y) $($_.Scale)%" }) -join '  |  ')"

# Show the picker, wait for it to build its overlays, then run $Drive, then return what it printed.
# Start a command that shows the overlay, and wait until the overlay says it is up (it writes a file
# when it is, instead of us guessing how long freezing the desktop takes on a slow machine).
function Start-Overlay([string[]]$Arguments, [string]$Name) {
    $ready = Join-Path $OutDir "$Name.ready"
    Remove-Item $ready -ErrorAction SilentlyContinue
    $env:SNAPEYE_PICK_READY_FILE = $ready
    $c = Start-Capture $snapeye $Arguments $Name
    Remove-Item Env:\SNAPEYE_PICK_READY_FILE -ErrorAction SilentlyContinue
    for ($i = 0; $i -lt 120 -and -not (Test-Path $ready) -and -not $c.Process.HasExited; $i++) { Start-Sleep -Milliseconds 250 }
    Start-Sleep -Milliseconds 300
    return $c
}

function Run-Pick([string[]]$PickArgs, [scriptblock]$Drive, [string]$Name) {
    $c = Start-Overlay (@('pick') + $PickArgs) $Name
    & $Drive
    return (Wait-Capture $c 20)
}

# --- region drag, down and to the right
$x = $primary.X + 100; $y = $primary.Y + 100
$r = Run-Pick @() { & $synth drag $x $y ($x + 400) ($y + 300) } 'pick1'
Check ($r -eq "region $x,$y,400x300") "drag right/down gives $x,$y,400x300 ($r)" "drag right/down: got '$r'"

# --- region drag, up and to the left gives the same rectangle
$r = Run-Pick @() { & $synth drag ($x + 400) ($y + 300) $x $y } 'pick2'
Check ($r -eq "region $x,$y,400x300") 'dragging up/left gives the same rectangle' "drag up/left: got '$r'"

# --- a click without a drag selects nothing; Esc then cancels
$r = Run-Pick @() { & $synth click ($x + 50) ($y + 50); Start-Sleep -Milliseconds 400; & $synth key esc } 'pick3'
Check ($r -eq 'cancelled') 'a bare click does not select; Esc cancels' "click then Esc: got '$r'"

# --- Esc cancels
$r = Run-Pick @() { & $synth key esc } 'pick4'
Check ($r -eq 'cancelled') 'Esc cancels' "Esc: got '$r'"

# --- a drag across the seam between two displays
if ($displays.Count -ge 2) {
    $sorted = $displays | Sort-Object X, Y
    $left = $sorted[0]; $right = $sorted[1]
    if (($left.X + $left.W) -eq $right.X) {
        $top = [math]::Max($left.Y, $right.Y)
        $sx = $right.X - 150; $sy = $top + 50
        $r = Run-Pick @() { & $synth drag $sx $sy ($sx + 400) ($sy + 200) } 'pick5'
        Check ($r -eq "region $sx,$sy,400x200") "a drag across two displays gives $sx,$sy,400x200 ($r)" "drag across displays: got '$r'"
    } else { Write-Host 'skip  displays do not touch side by side; no seam to drag across' }
}

# --- window mode: a window with a known title, picked with Space then a click
$title = 'SnapEye Pick Target'
$form = Start-Process (Join-Path $Dir 'testwindow.exe') -PassThru -NoNewWindow -ArgumentList '--title', "`"$title`"", '--x', '260', '--y', '240', '--w', '500', '--h', '350'
try {
    $target = $null
    for ($i = 0; $i -lt 30 -and -not $target; $i++) { Start-Sleep -Milliseconds 500; $target = Get-Windows $snapeye | Where-Object { $_.Title -eq $title } | Select-Object -First 1 }
    if (-not $target) { Write-Host 'windows SnapEye can see:'; Get-Windows $snapeye | ForEach-Object { Write-Host "  $($_.Id) $($_.Title)" }; Fail 'the test window never appeared'; Finish }
    Write-Host "target window: id $($target.Id) $($target.W)x$($target.H) at $($target.X),$($target.Y)"
    $cx = $target.X + [int]($target.W / 2); $cy = $target.Y + [int]($target.H / 2)

    $r = Run-Pick @('--window') { & $synth move $cx $cy; Start-Sleep -Milliseconds 400; & $synth click $cx $cy } 'pick6'
    Check ($r -eq "window $($target.Id) $title") 'window mode: pointing at a window and clicking picks it' "window mode: got '$r', wanted 'window $($target.Id) $title'"

    $r = Run-Pick @() { & $synth key space; Start-Sleep -Milliseconds 400; & $synth move $cx $cy; Start-Sleep -Milliseconds 400; & $synth click $cx $cy } 'pick7'
    Check ($r -eq "window $($target.Id) $title") 'Space switches from area to window mode' "Space toggle: got '$r'"

    # A picture of the overlay mid-drag (WGC sees the overlay like any other window).
    $c = Start-Overlay @('pick') 'pick8'
    & $synth drag ($x) ($y) ($x + 600) ($y + 320) hold
    & $snapeye shot -o "$OutDir/overlay-drag.png" | Out-Null
    & $synth up
    $r = Wait-Capture $c 20
    Check ($r -eq "region $x,$y,600x320") 'dragging with the button held, then releasing' "held drag: got '$r'"
    Check (Test-Path "$OutDir/overlay-drag.png") 'captured a picture of the overlay while dragging' 'no overlay picture'

    $c = Start-Overlay @('pick', '--window') 'pick9'
    & $synth move $cx $cy
    Start-Sleep -Milliseconds 700
    & $snapeye shot -o "$OutDir/overlay-window.png" | Out-Null
    & $synth key esc
    [void](Wait-Capture $c 20)

    # shot --pick: the picked area comes out as a file of exactly that size, cut from what was on screen.
    $c = Start-Overlay @('shot', '--pick', 'region', '-o', "$OutDir/picked.png") 'pick10'
    & $synth drag ($x + 20) ($y + 20) ($x + 460) ($y + 340)
    $r = Wait-Capture $c 20
    Check (Test-Path "$OutDir/picked.png") "shot --pick region wrote a file ($r)" "shot --pick wrote nothing ($r)"
    if (Test-Path "$OutDir/picked.png") {
        $img = [System.Drawing.Bitmap]::new((Resolve-Path "$OutDir/picked.png").Path)
        Check (($img.Width -eq 440) -and ($img.Height -eq 320)) 'the picked picture is exactly 440x320' "picked picture is $($img.Width)x$($img.Height)"
        $img.Dispose()
    }
} finally {
    if ($form -and -not $form.HasExited) { Stop-Process -Id $form.Id -Force }
}
Finish
