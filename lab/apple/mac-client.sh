#!/bin/sh
# Compile and play with the unchanged reference Mac client and current local package.
set -eu
test "$#" -eq 1 || { echo "Expected the extracted package directory." >&2; exit 2; }
package=$(cd "$1" && pwd -P)
test -d "$package/XVPBridge.xcframework" || exit 2
cmp packages/xvp-apple/Package.swift "$package/Package.swift"
diff -qr packages/xvp-apple/Sources "$package/Sources"
work=$(mktemp -d "${TMPDIR:-/tmp}/xvp-mac-client.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/packages"
cp -R lab/apple/compat/macos "$work/packages/macos"
# Preserve the old app's relative package and fixture paths without
# sharing SwiftPM build products with the caller.
for name in Package.swift Sources Tests XVPBridge.xcframework; do
    ditto "$package/$name" "$work/packages/xvp-apple/$name"
done
# The clips are a link into the repository.
fixtures="$work/packages/xvp-apple/Tests/XVPTests/Fixtures"
rm -rf "$fixtures"
cp -R testdata "$fixtures"
cd "$work/packages/macos"
# An app that updates has to raise this one number, and nothing else.
sed -i '' 's/\.macOS("14\.4")/.macOS(.v15)/' Package.swift
grep -Fq '.macOS(.v15)' Package.swift
xcrun swift test -c release --jobs 4 --no-parallel -Xswiftc -warnings-as-errors
