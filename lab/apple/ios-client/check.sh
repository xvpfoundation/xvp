#!/bin/sh
# Probe a copy of the Swift package through its public API. Run at repo root.
set -eu
test "$#" -eq 2 || { echo "Expected package directory and either macos or a simulator UDID." >&2; exit 2; }
test -f "$1/Package.swift" && test -d "$1/XVPBridge.xcframework" || exit 2
work=$(mktemp -d "${TMPDIR:-/tmp}/xvp-channel.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/reader/Tests/XVPTests"
for name in Package.swift Sources Tests/XVPTests/Fixtures XVPBridge.xcframework; do
    ditto "$1/$name" "$work/reader/$name"
done
if test -n "${XVP_EIGHT:-}"; then
    cp lab/apple/ios-client/EightTests.swift "$work/reader/Tests/XVPTests/"
    fixture=$(realpath "$XVP_EIGHT")
    shasum -a 256 "$fixture"
    cd "$work/reader"
    if [ "$2" = macos ]; then
        XVP_EIGHT="$fixture" xcrun swift test --no-parallel --jobs 4 -Xswiftc -warnings-as-errors --filter EightTests
        exit 0
    fi
    TEST_RUNNER_XVP_EIGHT="$fixture" xcodebuild -scheme XVP -destination "id=$2" \
        -derivedDataPath "$work/build" -parallel-testing-enabled NO -jobs 2 \
        -only-testing:'XVPTests/EightTests' test
    exit 0
fi
cp lab/apple/ios-client/ChannelTests.swift "$work/reader/Tests/XVPTests/"
printf '1\n00:00:00,000 --> 00:00:01,900\nDefault\n\n' > "$work/default.srt"
make_channel() {
    printf '1\n00:00:00,000 --> 00:00:01,900\n%s\n\n' "$1" > "$work/forced.srt"
    ffmpeg -v error -n -f lavfi -i "color=$2:size=320x180:rate=24:duration=2" \
        -f lavfi -i "sine=frequency=$3:sample_rate=48000:duration=2" \
        -i "$work/default.srt" -i "$work/forced.srt" -map 0:v -map 1:a -map 2:s -map 3:s \
        -disposition:s:0 default -disposition:s:1 forced \
        -metadata:s:s:0 language=eng -metadata:s:s:1 language=fra \
        -c:v "$4" -threads 1 -g 12 -c:a pcm_s16le -c:s srt -fflags +bitexact "$work/$1.mkv"
    ffprobe -v error -show_entries stream=codec_name:stream_tags=language:stream_disposition=default,forced -of compact "$work/$1.mkv"
    shasum -a 256 "$work/$1.mkv"
}
make_channel Alpha red 440 ffv1
make_channel Bravo blue 880 libx264
cd "$work/reader"
if [ "$2" = macos ]; then
    XVP_CHANNELS="$work" xcrun swift test --no-parallel --jobs 4 -Xswiftc -warnings-as-errors --filter ChannelTests
    exit 0
fi
TEST_RUNNER_XVP_CHANNELS="$work" xcodebuild -scheme XVP -destination "id=$2" \
    -derivedDataPath "$work/build" -parallel-testing-enabled NO -jobs 2 \
    -only-testing:'XVPTests/ChannelTests' test
