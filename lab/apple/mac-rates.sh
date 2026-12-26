#!/bin/sh
# Generate short constant-rate inputs for the opt-in display-link test.
set -eu
test "$#" -eq 1 || exit 2
mkdir "$1"
for hz in 24 25 30 50 60 120; do
    ffmpeg -v error -n -f lavfi -i "testsrc2=size=320x180:rate=$hz:duration=5" \
        -c:v libx264 -threads 1 -pix_fmt yuv420p -g "$hz" -bf 0 -fflags +bitexact "$1/$hz.mp4"
    ffprobe -v error -select_streams v -show_entries stream=codec_name,avg_frame_rate,nb_frames \
        -of compact "$1/$hz.mp4"
    shasum -a 256 "$1/$hz.mp4"
done
