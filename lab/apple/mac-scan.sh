#!/bin/sh
# Use AVAssetReader's sample provider on macOS 26+ as a second decode.
# This is a package consumer. The SDK and clip stay untouched.
set -eu
if [ "$#" -ne 1 ]; then
  echo 'Usage: sh lab/apple/mac-scan.sh PATH_TO_EXTRACTED_MAC_SDK' >&2
  exit 2
fi
root=$(CDPATH= cd -- "$(dirname "$0")/../.." && pwd)
reader=$(CDPATH= cd -- "$1" && pwd)
cd "$root"
node --input-type=module -e '
  import { sustainedFixture } from "./lab/shared/server.mjs"
  const clip = await sustainedFixture()
  console.log("XVP LONG fixture", clip.sha256, clip.bytes)
'
work=$(mktemp -d "${TMPDIR:-/tmp}/xvp-long.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/reader/Tests/XVPTests"
for entry in Package.swift Sources Tests/XVPTests/Fixtures XVPBridge.xcframework; do
  ditto "$reader/$entry" "$work/reader/$entry"
done
cp lab/apple/ios-client/LongReadTests.swift "$work/reader/Tests/XVPTests/"
rc=0
XVP_LONG_READ="$root/.lab/sustained/4k60.mp4" \
  xcrun swift test -c release --jobs 3 --package-path "$work/reader" \
  -Xswiftc -warnings-as-errors --filter LongReadTests >"$work/output" 2>&1 || rc=$?
cat "$work/output"
test "$rc" -eq 0 || exit "$rc"
grep -q 'Test compareFullRead() passed after' "$work/output"
for route in AVAssetReader CPU VideoToolbox; do
  test "$(grep -c "^XVP LONG $route frames=7800 " "$work/output")" -eq 1
done
