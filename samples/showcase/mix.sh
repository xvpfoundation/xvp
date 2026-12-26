#!/bin/bash
# Keep the intermediate render so scoring and subtitle edits never require a new GPU pass.
set -euo pipefail
cd "$(dirname "$0")/../.."
work=.tools/night-signal
source_dir=samples/showcase
mkdir -p artifacts "$work"
rustc -O --edition 2024 "$source_dir/score.rs" -o "$work/score"
(cd "$work" && ./score)
bash "$source_dir/narrate.sh"

# Keep the MP4 color tags and the H.264 bitstream consistent on both encodes.
mux() {
  local narrators=() bsf=h264_metadata arabic=arabic.srt
  if [[ $2 == *-8K.mp4 ]]; then bsf=hevc_metadata; fi
  if [[ $2 == artifacts/* ]]; then
    arabic=narrated-ar.srt
    narrators=(-map 7:a -map 8:a -metadata:s:a:2 language=eng -metadata:s:a:2 handler_name="English narration"
      -metadata:s:a:3 language=ara -metadata:s:a:3 handler_name="السرد العربي" -disposition:a:2 0 -disposition:a:3 0)
  fi
  ffmpeg -loglevel error -y -i "$1" \
    -f f32le -ar 48000 -ac 2 -i "$work/mix.f32" \
    -f f32le -ar 48000 -ac 2 -i "$work/coast.f32" \
    -i "$source_dir/english.srt" -i "$source_dir/$arabic" -f ffmetadata -i "$source_dir/chapters.txt" \
    -i "$source_dir/foley.flac" -i artifacts/Night-Signal-EN.m4a -i artifacts/Night-Signal-AR.m4a \
    -filter_complex "[6:a]asplit=2[wet][dry]; \
      [1:a][wet]amix=inputs=2:weights='1 1.31':normalize=0:duration=first[main]; \
      [2:a][dry]amix=inputs=2:normalize=0:duration=first,volume=4dB[coast]" \
    -map 0:v -map '[main]' -map '[coast]' ${narrators[@]+"${narrators[@]}"} -map 3:s -map 4:s -map_metadata 5 -map_chapters 5 \
    -c:v copy -colorspace bt709 -color_trc bt709 -color_primaries bt709 \
    -bsf:v "${bsf}=colour_primaries=1:transfer_characteristics=1:matrix_coefficients=1" \
    -c:a:0 aac -b:a:0 192k -c:a:1 aac -b:a:1 192k -c:a:2 copy -c:a:3 copy -c:s mov_text \
    -metadata:s:a:0 handler_name="Music and sea" -metadata:s:a:0 language=zxx \
    -metadata:s:a:1 handler_name="Sea and signals" -metadata:s:a:1 language=zxx \
    -metadata:s:s:0 language=eng -metadata:s:s:0 handler_name=English \
    -metadata:s:s:1 language=ara -metadata:s:s:1 handler_name=العربية \
    -disposition:a:0 default -disposition:a:1 0 -disposition:s:0 default -disposition:s:1 0 \
    -movie_timescale 1000 -movflags +faststart "$work/mux.tmp.mp4"
  mv "$work/mux.tmp.mp4" "$2"
}
if [[ ${1:-} == --8k ]]; then
  mux "$work/eight/master.mp4" artifacts/Night-Signal-8K.mp4
  exit
fi
if [[ ${1:-} == --uhd ]]; then
  mux "$work/uhd.mp4" artifacts/Night-Signal-4K.mp4
  exit
fi

# Keep the larger render for local projection. The web player has a fixed bandwidth budget.
if [[ ! -f "$work/web.mp4" || "$work/web.mp4" -ot "$work/picture.mp4" || "$work/web.mp4" -ot "$0" ]]; then
  encode=(ffmpeg -loglevel error -y -i "$work/picture.mp4" -an -c:v libx264 -preset medium
    -b:v 4800k -g 48 -sc_threshold 0 -force_key_frames 0,12,24,36,48 -passlogfile "$work/encode")
  "${encode[@]}" -pass 1 -f null -
  "${encode[@]}" -pass 2 "$work/web.tmp.mp4"
  mv "$work/web.tmp.mp4" "$work/web.mp4"
fi

mux "$work/picture.mp4" artifacts/Night-Signal.mp4
mux "$work/web.mp4" samples/night-signal.mp4
ffmpeg -loglevel error -y -i artifacts/Night-Signal.mp4 -map 0:a:0 -c:a copy \
  -map_chapters -1 -movflags +faststart artifacts/Night-Signal.m4a
