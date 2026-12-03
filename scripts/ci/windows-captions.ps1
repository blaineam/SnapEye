# Live captions while recording: a person (the Windows speech voice) talks through the speaker, SnapEye
# records the system sound with captions on, and must write .srt and .vtt files beside the video with what
# was said, with times inside the video, and keep the caption showing now in a file while it is spoken.
# Vosk and its small English model are fetched by the workflow (pinned SHA-256) and used only by this test.
#   windows-captions.ps1 -Dir target/debug -Lib <libvosk.dll> -Model <model folder> [-OutDir shots]
param([Parameter(Mandatory = $true)][string]$Dir, [Parameter(Mandatory = $true)][string]$Lib, [Parameter(Mandatory = $true)][string]$Model, [string]$OutDir = 'shots')
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'windows-test-lib.ps1')
$snapeye = Join-Path $Dir 'snapeye-cli.exe'; $probe = Join-Path $Dir 'probe.exe'
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
Add-Type -AssemblyName System.Speech

# What is said: a few plain sentences with distinctive words.
$said = 'Good morning everyone. Thank you for coming to the meeting today. We will start with the budget and then the schedule.'
$expect = @('good', 'morning', 'everyone', 'thank', 'meeting', 'budget', 'schedule')
$wav = Join-Path $OutDir 'speech.wav'
$synth = New-Object System.Speech.Synthesis.SpeechSynthesizer
$synth.SetOutputToWaveFile($wav)
$synth.Speak($said)
$synth.Dispose()
Write-Host "spoken clip: $((Get-Item $wav).Length) bytes"

$video = "$OutDir/captioned.mp4"
$live = "$OutDir/now.txt"
Remove-Item $video, "$OutDir/captioned.srt", "$OutDir/captioned.vtt", $live -ErrorAction SilentlyContinue
$c = Start-Capture $snapeye @('record', '--display', '0', '--fps', '30', '--no-cursor', '--seconds', '18', '--audio', 'system', '--captions', '--captions-lib', $Lib, '--captions-model', $Model, '--captions-live-file', $live, '-o', $video) 'captions'
for ($i = 0; $i -lt 240 -and -not ((Test-Path $c.Out) -and (Select-String -Path $c.Out -Pattern 'recording to' -Quiet -ErrorAction SilentlyContinue)); $i++) { Start-Sleep -Milliseconds 250 }
Start-Sleep -Seconds 1
# Play it, and watch the live caption file while it is spoken.
$player = New-Object System.Media.SoundPlayer $wav
$player.Play()
$seen = New-Object System.Collections.ArrayList
for ($i = 0; $i -lt 100; $i++) {
    Start-Sleep -Milliseconds 200
    if (Test-Path $live) { $t = (Get-Content $live -Raw -ErrorAction SilentlyContinue); if ($t -and $t.Trim()) { [void]$seen.Add($t.Trim()) } }
}
$out = Wait-Capture $c 90
Write-Host "[recorder] $($out -replace '\r?\n', ' | ')"
Check (($c.Process.ExitCode -eq 0) -and ($out -match 'captions: \d+ caption')) 'recorded with captions' "recording with captions failed: $out"

Check (@($seen).Count -gt 0) "a caption showed while it was spoken (live file said: '$($seen | Select-Object -Last 1)')" 'the live caption file stayed empty while the clip was spoken'
$srt = "$OutDir/captioned.srt"; $vtt = "$OutDir/captioned.vtt"
Check ((Test-Path $srt) -and (Test-Path $vtt)) 'the .srt and .vtt files were written beside the video' 'the caption files were not written beside the video'
if (Test-Path $srt) {
    $text = (Get-Content $srt -Raw).ToLower()
    Write-Host '--- captioned.srt'; Write-Host $text
    $hit = @($expect | Where-Object { $text -match "\b$_\b" })
    Check ($hit.Count -ge 4) "the captions hold what was said ($($hit.Count) of $($expect.Count) key words: $($hit -join ', '))" "the captions are missing what was said (only $($hit.Count) of $($expect.Count) key words: $($hit -join ', '))"
    # Times: every cue starts inside the video (0 to 18 s) and in order.
    $times = [regex]::Matches($text, '(\d\d):(\d\d):(\d\d),(\d\d\d) --> (\d\d):(\d\d):(\d\d),(\d\d\d)')
    $starts = @($times | ForEach-Object { [int]$_.Groups[2].Value * 60 + [int]$_.Groups[3].Value + [int]$_.Groups[4].Value / 1000 })
    Check ($starts.Count -ge 1 -and ($starts | Where-Object { $_ -gt 18.5 }).Count -eq 0 -and $starts[0] -ge 0.5) "caption times sit inside the recording (first at $($starts[0]) s, $($starts.Count) cues)" "caption times are off: $($starts -join ', ')"
}
if (Test-Path $vtt) { Check ((Get-Content $vtt -Raw).StartsWith('WEBVTT')) 'the .vtt file is WebVTT' 'the .vtt file is not WebVTT' }
if (Test-Path $video) {
    $p = (& $probe $video '--fps' '30' '--audio-streams' '1' 2>&1 | Out-String).Trim()
    Check ($LASTEXITCODE -eq 0) 'the video itself is fine' "the video failed its checks: $p"
}
# Without Vosk named, captions are refused with a reason.
$bad = (& $snapeye record --display 0 --seconds 1 --captions -o "$OutDir/nocap.mp4" 2>&1 | Out-String)
Check (($LASTEXITCODE -ne 0) -and ($bad -match 'Vosk')) 'captions without a recogniser are refused with a reason' "captions without Vosk were not refused clearly: $bad"
Finish
