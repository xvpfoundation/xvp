#!/bin/sh
# Plays a stream or a film in a window of the lab and records when each picture was shown.
set -eu
if [ "$#" -ne 7 ]; then
  echo 'Usage: run.sh BUILD SCREEN_INDEX side|resize|switch|screen cpu|videotoolbox normal|reserve clean|stall live|uhd' >&2
  exit 2
fi
root=$(CDPATH= cd -- "$(dirname "$0")/../../.." && pwd)
build=$(CDPATH= cd -- "$1" && pwd)
shift
app="$build/XVPWindowLab.app"
test -x "$app/Contents/MacOS/XVPWindowLab"
out=$(mktemp -d "$build/run.XXXXXXXX")
echo "Raw timing evidence in $out" >&2
case "$6" in
  live)
    file=live
    ;;
  uhd)
    file="$out/4k60.mp4"
    cp "$root/.lab/sustained/4k60.mp4" "$file"
    shasum -a 256 "$file" > "$out/media.sha256"
    ;;
  *) exit 2 ;;
esac
/usr/bin/open -n -g -W --stdout "$out/window.log" --stderr "$out/window.err" "$app" \
  --args "$1" "$2" "$3" "$4" "$5" "$file"
if [ "$6" = uhd ]; then rm "$file"; fi
node "$root/lab/apple/mac-window.mjs" "$out/window.log" "$@"
