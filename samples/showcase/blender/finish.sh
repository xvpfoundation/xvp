#!/bin/bash
# Finish shots independently so a pickup never invalidates unrelated frames.
set -euo pipefail
cd "$(dirname "$0")/../../.."
w=.tools/night-signal/blender
mkdir -p "$w/reels" artifacts
swiftc -O samples/showcase/Render.swift -o "$w/finish-$$"
trap 'rm -f "$w/finish-$$" "$w/reels/list-$$"' EXIT
shots=(1 61 181 289 445 577 685 745 865 1009 1297 1441)
finish_shot() {
  local first=$1 end=
  for n in "${shots[@]}"; do
    if [[ $n -gt $first ]]; then end=$n; break; fi
  done
  [[ -n $end && $first -ge 1 ]] || return 2
  local count=$((end-first)) start
  start=$(awk -v first="$first" 'BEGIN { printf "%.9f", (first-1)/24 }')
  echo "Compositing frames $first through $((end-1))"
  ffmpeg -loglevel error -threads 4 -framerate 24 -start_number "$first" -i "$w/frames/%04d.png" \
    -frames:v "$count" -pix_fmt rgba -f rawvideo - \
    | "$w/finish-$$" samples/showcase/Night.metal 3840 2160 "$count" "$start" \
    | ffmpeg -loglevel error -y -f rawvideo -pixel_format rgba -video_size 3840x2160 -framerate 24 -i - \
      -vf "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p" \
      -colorspace bt709 -color_trc bt709 -color_primaries bt709 \
      -c:v libx264 -preset fast -crf 14 -g 48 -keyint_min 1 -force_key_frames "expr:eq(mod(n+$first-1,288),0)" \
      "$w/reels/$first.tmp.mp4"
  mv "$w/reels/$first.tmp.mp4" "$w/reels/$first.mp4"
}
if [[ ${1:-} == --cover ]]; then
  ffmpeg -v error -i "$w/proof/1169.png" -pix_fmt rgba -f rawvideo - \
    | "$w/finish-$$" samples/showcase/Night.metal 3840 2160 1 cover \
    | ffmpeg -v error -y -f rawvideo -pixel_format rgba -video_size 3840x2160 -i - \
      -frames:v 1 -update 1 artifacts/Night-Signal-Cover.png
  exit
fi
if [[ $# -gt 0 && $1 != --join ]]; then
  for f in "$@"; do finish_shot "$f"; done
  exit
fi
for f in "${shots[@]:0:11}"; do
  if [[ ${1:-} != --join ]]; then finish_shot "$f"; fi
  echo "file '$f.mp4'" >> "$w/reels/list-$$"
done
ffmpeg -v error -y -f concat -safe 0 -i "$w/reels/list-$$" -c copy "$w/../uhd.tmp.mp4"
[[ $(ffprobe -v error -select_streams v -show_entries stream=nb_frames -of csv=p=0 "$w/../uhd.tmp.mp4") == 1440 ]]
mv "$w/../uhd.tmp.mp4" "$w/../uhd.mp4"
rm "$w/reels/list-$$"
ffmpeg -v error -y -i "$w/../uhd.mp4" -vf scale=1920:1080:flags=lanczos -c:v libx264 \
  -preset medium -crf 13 -g 48 -keyint_min 24 -force_key_frames 0,12,24,36,48 "$w/../picture.tmp.mp4"
mv "$w/../picture.tmp.mp4" "$w/../picture.mp4"
