#!/bin/sh
# Stage a local AppKit timing probe beside its own private logs.
set -eu
cd "$(dirname "$0")"
pkg=${1:-../../../packages/xvp-apple}
lib="$pkg/.build/debug"
test -f "$lib/libXVP.a" || {
  echo 'Build the debug Swift package first' >&2
  exit 1
}
dir=$(mktemp -d /private/tmp/xvp-window.XXXXXXXX)
app="$dir/XVPWindowLab.app"
mkdir -p "$app/Contents/MacOS"
cp Info.plist "$app/Contents/"
xcrun swiftc -parse-as-library -target "$(uname -m)-apple-macosx15.0" -swift-version 6 \
  -warnings-as-errors -I "$lib" -I "$lib/include" -L "$lib" -lXVP \
  -framework VideoToolbox -framework CoreText -lc++ -liconv \
  "$pkg/Tests/XVPTests/WindowVisibility.swift" "$pkg/Tests/XVPTests/FrameMarker.swift" Window.swift Recovery.swift Motion.swift Receiver.swift -o "$app/Contents/MacOS/XVPWindowLab"
codesign --force --sign - "$app"
codesign --verify "$app"
shasum -a 256 "$lib/libXVP.a" "$lib/libxvp_apple.a" "$app/Contents/MacOS/XVPWindowLab" > "$dir/build.sha256"
echo "$dir"
