#!/bin/sh
# From the repository root with the loopback lab on 5185.
set -eu
test "$#" -eq 1 && test -d "$1/XVPBridge.xcframework" || exit 2
work=$(mktemp -d "${TMPDIR:-/tmp}/xvp-keys.XXXXXXXX")
server=
cleanup() {
    if [ -n "$server" ]; then
        kill "$server" 2>/dev/null || true
        wait "$server" 2>/dev/null || true
    fi
    rm -rf "$work"
}
trap cleanup EXIT
tests="$work/reader/Tests/XVPTests"
mkdir -p "$tests/Fixtures"
for name in Package.swift Sources XVPBridge.xcframework; do
    ditto "$1/$name" "$work/reader/$name"
done
cp "$1/Tests/XVPTests/Fixtures/Clip.mp4" "$tests/Fixtures/"
cp "$1/Tests/XVPTests/LabURL.swift" lab/apple/ios-keys/Host.swift lab/apple/ios-keys/*Tests.swift "$tests/"
node lab/apple/ios-keys.mjs > "$work/port" &
server=$!
for n in $(seq 1 100); do
    port=$(sed -n 's/^TEST_RUNNER_XVP_KEY_PORT=\([0-9][0-9]*\)$/\1/p' "$work/port")
    if [ -n "$port" ]; then break; fi
    kill -0 "$server" || exit 1
    sleep 0.1
done
test -n "$port"
XVP_HARNESS=1 XVP_KEY_PORT="$port" xcrun swift test --package-path "$work/reader" \
    --no-parallel --jobs 4 -Xswiftc -warnings-as-errors --filter "${XVP_KEY_FILTER:-CodecTests}"
