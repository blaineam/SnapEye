#!/usr/bin/env bash
# Generates the spoken test clips for the standby/resume tests with espeak-ng (GPL-3.0). It is a
# separate command-line tool that only runs in CI to make test audio: nothing of it is linked into,
# or shipped with, SnapEye. Usage: speech-clips.sh <output folder>
set -euo pipefail
out="${1:?output folder}"
mkdir -p "$out"
say() { espeak-ng -v en-us -s 150 -w "$out/$1.wav" "$2"; }
say standby__cut-the-feed "Studio, cut the feed."
say standby__please-stand-by "Studio, please stand by."
say resume__were-back "Studio, we're back."
say cancel__cancel "Studio, cancel."
say none__no-attention "Cut the feed."
say none__near-seed "Studio, cut the seed."
say none__near-standup "Studio, please stand up."
say none__other-command "Studio, turn up the lights."
say none__chatter-1 "Good morning everyone, thank you for coming. We will cut the cake after the service and be back in five minutes."
say none__chatter-2 "Please turn to page forty two, and we will stand by for the announcements while the band comes forward."
ls -l "$out"
