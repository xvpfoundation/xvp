#!/bin/sh
# Writes marker.mp4, whose two halves in red and blue show on a recording when the picture begins.
set -eu
ffmpeg -nostdin -loglevel error -n \
  -f lavfi -i 'color=c=red:s=1920x1080:r=60:d=6,drawbox=x=iw/2:y=0:w=iw/2:h=ih:c=blue:t=fill' \
  -f lavfi -i 'sine=frequency=440:sample_rate=48000:duration=6' \
  -c:v libx264 -pix_fmt yuv420p -g 60 -c:a aac -movflags +faststart marker.mp4
