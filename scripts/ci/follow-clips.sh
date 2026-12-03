#!/usr/bin/env bash
# Generates the audio for the autopilot end-to-end tests with espeak-ng (GPL-3.0), a separate
# command-line tool that only runs in CI to make test audio: nothing of it is linked into or shipped
# with SnapEye. Usage: follow-clips.sh <data folder> <output folder>
#
# Speech: one clip per sermon sentence. "Sung-like": one clip per lyric line, slowed down and held
# at a different pitch per line. This is an APPROXIMATION of singing (a robotic voice reading the
# lyrics slowly), not a sung voice; see design/STUDIO-FOLLOW.md for what it cannot show.
set -euo pipefail
data="${1:?data folder}"; out="${2:?output folder}"
mkdir -p "$out"
i=0
while IFS='|' read -r slide text; do
  # one clip per sentence, so a slide's talk is several clips
  n=0
  while IFS= read -r sent; do
    [ -z "$sent" ] && continue
    espeak-ng -v en-us -s 150 -w "$out/sermon-$(printf %02d $i)-s${slide}-$n.wav" "$sent"
    n=$((n+1)); i=$((i+1))
  done < <(echo "$text" | sed 's/\([.?!]\) /\1\n/g')
done < "$data/sermon.txt"
pitches=(40 55 48 62 45 58 50 66)
j=0
while IFS='|' read -r sec text; do
  p=${pitches[$((j % 8))]}
  espeak-ng -v en-us -s 95 -p "$p" -g 4 -w "$out/sung-$(printf %02d $j)-$sec.wav" "$text"
  j=$((j+1))
done < "$data/song.txt"
ls "$out" | wc -l
