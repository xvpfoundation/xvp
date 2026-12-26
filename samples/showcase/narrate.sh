#!/bin/bash
# Add alternate narration without changing the track layout of the player fixture.
set -euo pipefail
cd "$(dirname "$0")/../.."
work=.tools/night-signal
mkdir -p "$work"
voice_mix() {
  local tag=$1 iso=$2 code=$3
  shift 3
  local duck=1
  # Cue the music dips in advance of the consonants. Release into each answer.
  for interval in "$@"; do
    local start=${interval%-*} end=${interval#*-}
    # Give the soft recognition line a little more room over the string swell.
    local depth=.27
    if [[ $start == 39.* ]]; then depth=.306; fi
    # A half cosine eases into each dip without a sudden change in slope.
    duck+="-$depth*(1-cos(PI*clip(min((t-$start+.24)/.24,($end+.39-t)/.39),0,1)))"
  done
  ffmpeg -v error -y -f f32le -ar 48000 -ac 2 -i "$work/mix.f32" \
    -i samples/showcase/foley.flac -i "samples/showcase/narration-$code.flac" \
    -filter_complex "[0:a][1:a]amix=inputs=2:weights='1 1.31':normalize=0:duration=first,volume='$duck':eval=frame[bed]; \
      [2:a]aecho=1:0.99:37|67:0.034|0.022,pan=stereo|c0=c0|c1=c0[voice]; \
      [bed][voice]amix=inputs=2:normalize=0:duration=first,alimiter=limit=0.82:attack=4:release=90:level=0:latency=1[out]" \
    -map '[out]' -c:a aac -b:a 224k -metadata:s:a:0 language="$iso" -movflags +faststart \
    "artifacts/Night-Signal-$tag.m4a"
}
voice_mix EN eng en 1.02-2.83 5.97-6.9 8.29-9.94 12.75-14.86 20.18-22.05 24.31-26.85 33.13-35.53 39.62-41.97 48.63-51.14
voice_mix AR ara ar 0.33-2.99 5.65-7.22 8.07-10.76 12.57-14.76 19.71-22.63 24.05-26.83 33.00-35.69 39.49-42.83 48.60-52.08

# Supply the site build with the approved stereo mixes independently of local exports.
ffmpeg -v error -y -i artifacts/Night-Signal-EN.m4a -i artifacts/Night-Signal-AR.m4a \
  -map 0:a -map 1:a -c:a copy -metadata:s:a:0 handler_name="English narration" \
  -metadata:s:a:1 handler_name="السرد العربي" -movflags +faststart "$work/narrated.m4a"
mv "$work/narrated.m4a" samples/showcase/narrated.m4a
