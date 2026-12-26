#!/bin/sh
# Exercise SwiftPM's source archive locally with the binary target of every platform.
# Run from a checkout matching the audited SDK, before assigning a version.
set -eu
test "$#" -eq 1 || { echo "Expected the directory containing the Apple package pair." >&2; exit 2; }
pair=$(cd "$1" && pwd -P)
python3 script/check-apple-package.py "$pair"
work=$(mktemp -d "${TMPDIR:-/tmp}/xvp-mac-archive.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
unzip -q "$pair/XVP-Apple.zip" -d "$work/reader"
(
    cd "$work/reader"
    xcrun swift package archive-source --output "$work/consumer.zip"
    xcrun swift package compute-checksum "$work/consumer.zip"
)
unzip -q "$work/consumer.zip" -d "$work/unpacked"
# SwiftPM may add .build to its working directory. Compare every path
# against a fresh extraction of the audited ZIP.
unzip -q "$pair/XVP-Apple.zip" -d "$work/reference"
diff -qr "$work/reference" "$work/unpacked/reader"
sh lab/apple/mac-client.sh "$work/unpacked/reader"
