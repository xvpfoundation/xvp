#!/bin/sh
# A short trial includes two deliberately stalled main-executor controls.
# Require zero losses on every off-main trial, including sustained playback.
set -eu
if [ "$#" -ne 3 ]; then
  echo 'Usage: receiver.sh BUILD cpu|vt|asset short|long' >&2
  exit 2
fi
case "$2" in cpu|vt|asset) ;; *) exit 2 ;; esac
case "$3" in
  short) mode=receiver; rows=4 ;;
  long) mode=receiver-long; rows=1 ;;
  *) exit 2 ;;
esac
root=$(CDPATH= cd -- "$(dirname "$0")/../../.." && pwd)
build=$(CDPATH= cd -- "$1" && pwd)
app="$build/XVPWindowLab.app"
test -x "$app/Contents/MacOS/XVPWindowLab"
out=$(mktemp -d "$build/receiver.XXXXXXXX")
echo "Raw receiver evidence in $out" >&2
file="$out/4k60.mp4"
cp "$root/.lab/sustained/4k60.mp4" "$file"
trap 'rm -f "$file"' EXIT
shasum -a 256 "$file" > "$out/media.sha256"
/usr/bin/open -n -g -W --stdout "$out/window.log" --stderr "$out/window.err" "$app" \
  --args "$mode" "$2" "$file"
cat "$out/window.log"
node "$root/lab/apple/mac-receiver.mjs" "$out/window.log" "$2" "$3" >"$out/checked.json"
test "$(grep -c "^XVP RECEIVER route=$2 " "$out/window.log")" -eq "$rows"
grep -qx 'XVP RECEIVER finished backgroundClean=true' "$out/window.log"
