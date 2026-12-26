#!/bin/sh
# Usage after an XVP simulator build-for-testing and starting the media lab.
# Use the same host and architecture for both already booted simulators.
set -eu
test "$#" -eq 3 || { echo "Pass exactly one .xctestrun file and two simulator IDs." >&2; exit 2; }
run=${1:?pass the simulator .xctestrun file}
phone=${2:?pass a booted iPhone simulator UDID}
pad=${3:?pass a booted iPad simulator UDID}
test "$phone" != "$pad"
mailbox=$(mktemp -d "${TMPDIR:-/tmp}/xvp-handoff.XXXXXXXX")
trap 'rm -rf "$mailbox"' EXIT
for n in 0 1 2 3; do mkdir "$mailbox/$n"; done
handoff_trial() {
    TEST_RUNNER_XVP_AUDIO_PROBE=1 TEST_RUNNER_XVP_HANDOFF="$mailbox" TEST_RUNNER_XVP_PHONE="$2" \
        xcodebuild test-without-building -xctestrun "$run" -destination "id=$1" \
        -parallel-testing-enabled NO -only-testing:'XVPTests/CodecTests/pairedPlayback()'
}
handoff_trial "$phone" 1 &
first=$!
result=0
handoff_trial "$pad" 0 || result=1
wait "$first" || result=1
exit "$result"
