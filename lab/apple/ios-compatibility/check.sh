#!/bin/sh
# Run from the repository root with a local XVP package and simulator UDID.
set -eu
test "$#" -eq 2 || { echo "Expected a package directory and simulator UDID." >&2; exit 2; }
package=$(cd "$1" && pwd -P)
test -f "$package/Package.swift" && test -d "$package/XVPBridge.xcframework" || exit 2
# The snapshot describes this checkout. Reject an unrelated Swift wrapper
# even if the subset of operations used by this client happens to work.
cmp packages/xvp-apple/Package.swift "$package/Package.swift"
diff -qr packages/xvp-apple/Sources "$package/Sources"
work=$(mktemp -d "${TMPDIR:-/tmp}/xvp-client.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
snapshot=packages/xvp-apple/public-api.txt
fixture=lab/apple/compat
cp "$fixture/public-api.txt" "$work/previous"
# Check exact declaration lines. A new overload can still break source
# compatibility, so also compile and play through the unchanged older app.
if grep -Fvx -f "$snapshot" "$work/previous"; then
    echo "Missing or changed declarations from the compatibility fixture" >&2
    exit 1
else
    test "$?" -eq 1
fi
echo "XVP client, previous and current declarations"
wc -l "$work/previous" "$snapshot"
mkdir -p "$work/apps" "$work/packages" "$work/samples"
cp -R "$fixture/ios" "$work/apps/ios"
cp samples/night-signal.mp4 "$work/samples/"
mkdir -p "$work/lab/apple/ios-inputs"
cp lab/apple/ios-inputs/project.yml lab/apple/ios-compatibility/InputTests.swift "$work/lab/apple/ios-inputs/"
ln -s "$package" "$work/packages/xvp-apple"
cd "$work/lab/apple/ios-inputs"
xcodegen generate
xcodebuild -project InputCheck.xcodeproj -scheme InputCheck -destination "id=$2" \
    -derivedDataPath "$work/build" -parallel-testing-enabled NO -test-iterations 3 test
