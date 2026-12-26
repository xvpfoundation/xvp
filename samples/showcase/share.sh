#!/bin/bash
# Single-track copies keep the words intact on services that strip MP4 text tracks.
set -euo pipefail
cd "$(dirname "$0")/../.."
encoder=${FFMPEG:-ffmpeg}
if ! "$encoder" -hide_banner -filters 2> /dev/null | grep -w subtitles > /dev/null; then
  echo "Set FFMPEG to an FFmpeg build with the libass subtitles filter." >&2
  exit 1
fi

suffix=
if [[ ${1:-} == --uhd ]]; then suffix=-4K; fi
work=.tools/night-signal
mkdir -p artifacts "$work"
for language in english narrated-ar; do
  if [[ $language == english ]]; then
    font="Avenir Next Demi Bold"
    size=17
    tag=EN
  else
    font="Geeza Pro"
    size=20
    tag=AR
  fi
  # The SRT filter uses a 384 x 288 reference canvas. Leave room below the baseline.
  # Ask libass to detect paragraph direction so Arabic punctuation stays on the left.
  style="Encoding=-1,Fontname=$font,Fontsize=$size,PrimaryColour=&H00F3FAFF,OutlineColour=&H500E0710"
  style+=",BackColour=&H720E0710,BorderStyle=1,Outline=0.86,Shadow=0.48,MarginV=18,Alignment=2"
  "$encoder" -loglevel error -y -i "artifacts/Night-Signal$suffix.mp4" -i "artifacts/Night-Signal-$tag.m4a" \
    -map 0:v:0 -map 1:a:0 -map_chapters -1 -c:a copy \
    -vf "subtitles=samples/showcase/$language.srt:force_style='$style'" \
    -c:v libx264 -preset medium -crf 17 -pix_fmt yuv420p -g 48 \
    -movflags +faststart "$work/share$suffix-$tag.mp4"
  mv "$work/share$suffix-$tag.mp4" "artifacts/Night-Signal$suffix-$tag.mp4"
done


# Isolate the flight and reunion so the acting can be reviewed without dialogue or text.
"$encoder" -loglevel error -y -ss 42 -i "artifacts/Night-Signal$suffix.mp4" -t 12 \
  -map 0:v:0 -map 0:a:0 -map_metadata -1 -map_chapters -1 \
  -vf "fade=out:start_frame=277:nb_frames=10" -af "afade=in:d=0.16,afade=out:st=11.4:d=0.6" \
  -c:v libx264 -preset medium -crf 14 -pix_fmt yuv420p -g 48 \
  -c:a aac -b:a 224k -movflags +faststart "$work/reunion$suffix.mp4"
mv "$work/reunion$suffix.mp4" "artifacts/Night-Signal-Reunion$suffix.mp4"
