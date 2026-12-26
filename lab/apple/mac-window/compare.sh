#!/bin/bash
# New output directory, already built XVPWindowLab and generated video.
set -eu
if [ "$#" != 4 ]; then
  echo 'Usage: compare.sh paused|playing|sustained BUILD MOTION_MP4 NEW_FOLDER' >&2
  exit 2
fi
here=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
routes=(cpu mpv videotoolbox iina avplayer)
case "$1" in
  paused) ;;
  playing | sustained) routes+=(vlc) ;;
  *) exit 2 ;;
esac
test -d "$2/XVPWindowLab.app"
test -f "$3"
mkdir "$4"
xcrun swiftc -parse-as-library -swift-version 6 -warnings-as-errors -O "$here/ReadMotion.swift" -o "$4/observer"
shasum -a 256 "$2/XVPWindowLab.app/Contents/MacOS/XVPWindowLab" "$3" "$4/observer" "$here"/*.swift "$here"/*.mjs > "$4/inputs"
cp "$2/build.sha256" "$4/"
failed=0
count=${#routes[@]}
rounds=$count
if [ "$1" = sustained ]; then rounds=2; fi
for ((round = 0; round < rounds; round++)); do
  for ((step = 0; step < count; step++)); do
    route=${routes[$(((round + step) % count))]}
    if [ "$1" = sustained ] && [ "$round" = 1 ]; then
      route=${routes[$((count - 1 - step))]}
    fi
    label="$((round + 1))-$1-$route"
    code=0
    node "$here/compare.mjs" "$route" "$1" "$3" "$4/observer" "$2" "$4/$label.json" > "$4/$label.out" 2> "$4/$label.err" || code=$?
    echo "$label $code" | tee -a "$4/status" >&2
    if [ "$code" != 0 ]; then failed=1; fi
    sleep 0.25
  done
done
node "$here/report.mjs" "$1" "$4" || failed=1
exit "$failed"
