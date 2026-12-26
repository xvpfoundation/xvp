#!/bin/sh
# Checks that a window of the lab recovers when its renderer fails. Usage: recover.sh BUILD FILM
set -eu
build=$(CDPATH= cd -- "$1" && pwd)
app="$build/XVPWindowLab.app"
out=$(mktemp -d "$build/recover.XXXXXXXX")
echo "Raw recovery evidence in $out"
cp "$2" "$out/markers.mp4"
shasum -a 256 "$out/markers.mp4" > "$out/media.sha256"
/usr/bin/open -n -g -W --stdout "$out/window.log" --stderr "$out/window.err" "$app" --args recover "$out/markers.mp4"
cat "$out/window.log"
grep -qx 'XVP recovery passed' "$out/window.log"
