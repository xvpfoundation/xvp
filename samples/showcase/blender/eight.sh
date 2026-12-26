#!/bin/bash
# Keep the intermediate plates bounded to one shot on a 24 GB Mac.
set -euo pipefail
cd "$(dirname "$0")/../../.."
w=.tools/night-signal/eight
mkdir -p "$w"/{frames,reels,logs} artifacts
starts=(1 61 181 289 445 577 685 745 865 1009 1297 1441)
names=(Beacon Memory Below Lantern Perch Call Listen Answer Tide Return Home)
swiftc -O samples/showcase/Render.swift -o "$w/finish-$$"
trap 'rm -f "$w/finish-$$" "$w/list-$$"' EXIT
build8() {
  blender -b --factory-startup --python-exit-code 1 -P samples/showcase/blender/film.py -- "$1" --8k --save "${@:2}"
}
composite8() {
  local a=$1 count=$2 t
  t=$(awk -v a="$a" 'BEGIN{printf "%.10f",(a-1)/24}')
  echo "Rendering $count composite frames from $a"
  ffmpeg -v error -threads 3 -framerate 24 -start_number "$a" -i "$w/frames/%04d.png" -frames:v "$count" -pix_fmt rgba -f rawvideo - \
   | "$w/finish-$$" samples/showcase/Night.metal 7680 4320 "$count" "$t" \
   | ffmpeg -v error -y -f rawvideo -pixel_format x2rgb10le -s 7680x4320 -framerate 24 -i - \
    -vf "scale=out_color_matrix=bt709:out_range=tv,format=p010le" -colorspace bt709 -color_trc bt709 -color_primaries bt709 \
    -c:v hevc_videotoolbox -profile:v main10 -tag:v hvc1 -b:v 192M -g 48 -bf 0 \
    -force_key_frames "expr:eq(mod(n+$a-1,288),0)" "$w/reels/$a.tmp.mp4"
  [[ $(ffprobe -v error -select_streams v -show_entries stream=nb_frames -of csv=p=0 "$w/reels/$a.tmp.mp4") == "$count" ]]
  ffmpeg -v error -xerror -hwaccel videotoolbox -i "$w/reels/$a.tmp.mp4" -f null -
  mv "$w/reels/$a.tmp.mp4" "$w/reels/$a.mp4"
  if [[ ${KEEP_PLATES:-0} == 0 ]];then
    for ((n=a;n<a+count;n++));do printf -v path '%s/frames/%04d.png' "$w" "$n"; rm -f "$path"; done
  fi
}
if [[ ${1:-} == --cover ]];then
  build8 Cover 1169 --full
  ffmpeg -v error -i "$w/proof/1169.png" -pix_fmt rgba -f rawvideo - \
  | "$w/finish-$$" samples/showcase/Night.metal 7680 4320 1 cover \
  | ffmpeg -v error -y -f rawvideo -pix_fmt rgba -s 7680x4320 -i - -frames:v 1 -update 1 artifacts/Night-Signal-Cover.png
  exit
fi
if [[ ${1:-} != --join ]];then
  mode=${1:-all}
  [[ $mode == --plates ]] && shift
  if [[ $# -eq 0 ]];then set -- "${names[@]}";fi
  for shot in "$@"; do
    i=0
    until [[ ${names[i]} == "$shot" ]];do i=$((i+1)); done
    if [[ $mode != --plates ]]; then build8 "$shot" --animation;fi
    composite8 "${starts[i]}" "$((starts[i+1]-starts[i]))"
  done
  [[ $mode == all ]] || exit 0
fi
for a in "${starts[@]:0:11}";do echo "file 'reels/$a.mp4'" >> "$w/list-$$";done
ffmpeg -v error -y -f concat -safe 0 -i "$w/list-$$" -c copy -tag:v hvc1 "$w/master.mp4"
[[ $(ffprobe -v error -select_streams v -show_entries stream=nb_frames -of csv=p=0 "$w/master.mp4") == 1440 ]]
ffmpeg -v error -y -hwaccel videotoolbox -i "$w/master.mp4" -vf "scale=3840:2160:flags=lanczos,format=yuv420p" \
 -c:v libx264 -preset fast -crf 13 -g 48 -keyint_min 1 -force_key_frames 0,12,24,36,48 "$w/../uhd.tmp.mp4"
mv "$w/../uhd.tmp.mp4" "$w/../uhd.mp4"
ffmpeg -v error -y -i "$w/../uhd.mp4" -vf scale=1920:1080:flags=lanczos -c:v libx264 -preset medium -crf 13 \
 -g 48 -keyint_min 1 -force_key_frames 0,12,24,36,48 "$w/../picture.tmp.mp4"
mv "$w/../picture.tmp.mp4" "$w/../picture.mp4"
