# Generates the spoken test clips for the standby/resume tests with the speech engine built into
# Windows (SAPI), so nothing extra is installed. Usage: speech-clips.ps1 -Out <folder>
param([Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Speech
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$clips = [ordered]@{
    'standby__cut-the-feed'     = 'Studio, cut the feed.'
    'standby__please-stand-by'  = 'Studio, please stand by.'
    'resume__were-back'         = "Studio, we're back."
    'cancel__cancel'            = 'Studio, cancel.'
    'none__no-attention'        = 'Cut the feed.'
    'none__near-seed'           = 'Studio, cut the seed.'
    'none__near-standup'        = 'Studio, please stand up.'
    'none__other-command'       = 'Studio, turn up the lights.'
    'none__chatter-1'           = 'Good morning everyone, thank you for coming. We will cut the cake after the service and be back in five minutes.'
    'none__chatter-2'           = 'Please turn to page forty two, and we will stand by for the announcements while the band comes forward.'
}
$synth = New-Object System.Speech.Synthesis.SpeechSynthesizer
Write-Host "voice: $($synth.Voice.Name)"
$fmt = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono)
foreach ($k in $clips.Keys) {
    $synth.SetOutputToWaveFile((Join-Path $Out "$k.wav"), $fmt)
    $synth.Speak($clips[$k])
}
$synth.Dispose()
Get-ChildItem $Out | ForEach-Object { Write-Host "$($_.Name) $($_.Length)" }
