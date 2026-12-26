#!/bin/sh
# Run from the matching repository checkout with the private lab server on 5185.
# Store the exact ZIP hashes, catalogue bytes, test logs and reports together.
set -eu
test "$#" -eq 4 || {
    echo 'Expected distribution directory, simulator UDID, forced|automatic and fresh results directory.' >&2
    exit 2
}
case "$3" in
    forced) auto=0 ;;
    automatic) auto=1 ;;
    *) echo 'Expected forced or automatic.' >&2; exit 2 ;;
esac
dist=$(cd "$1" && pwd -P)
mkdir "$4"
out=$(cd "$4" && pwd -P)
python3 script/check-apple-package.py "$dist" > "$out/audit.json"
cp "$dist/XVP-Apple.sha256" "$out/"
git rev-parse HEAD > "$out/checkout"
git rev-parse --verify "${XVP_PACKAGE_REVISION:-HEAD}^{commit}" > "$out/revision"
git diff --quiet "$(cat "$out/revision")" -- .cargo Cargo.toml Cargo.lock rust-toolchain.toml \
    crates xtask codecs/configure.sh script/build-codecs.sh packages/xvp-apple testdata || {
    echo "Package inputs differ from the selected revision." >&2
    exit 1
}
curl -fsS http://127.0.0.1:5185/api/cases > "$out/catalogue.json"
work=$(mktemp -d "${TMPDIR:-/tmp}/xvp-matrix.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
ditto -x -k "$dist/XVP-Apple.zip" "$work/reader"
export TEST_RUNNER_XVP_MATRIX=all TEST_RUNNER_XVP_AUDIO_PROBE=1
export TEST_RUNNER_XVP_AUTO="$auto"
export TEST_RUNNER_XVP_TEST_SPEECH="$PWD/samples/speech"
export TEST_RUNNER_XVP_TEST_CONFORMANCE="$PWD/.lab/conformance/clips"
export TEST_RUNNER_XVP_TEST_EXTRA="$PWD/.lab/extra/clips"
export TEST_RUNNER_XVP_TEST_ELEMENTARY="$PWD/.lab/elementary/clips"
for file in "$TEST_RUNNER_XVP_TEST_AMR_NB" "$TEST_RUNNER_XVP_TEST_AMR_WB" "$TEST_RUNNER_XVP_TEST_APE" "$TEST_RUNNER_XVP_TEST_VVC"; do
    case "$file" in
        /*) test -f "$file" ;;
        *) echo "Use absolute paths to the four optional media inputs." >&2; exit 2 ;;
    esac
done
status=0
(
    cd "$work/reader" || exit 1
    xcodebuild -scheme XVP -destination "platform=iOS Simulator,id=$2" \
        -derivedDataPath "$work/build" -jobs 3 -parallel-testing-enabled NO \
        -only-testing:'XVPTests/CodecTests/codecMatrix()' \
        -only-testing:'XVPTests/CodecTests/localConformance(_:)' \
        -only-testing:'XVPTests/CodecTests/optionalSpeech()' \
        -only-testing:'XVPTests/CodecTests/optionalVVC()' \
        -only-testing:'XVPTests/CodecTests/optionalAPE()' \
        -only-testing:'XVPTests/CodecTests/optionalAMRNB()' \
        -only-testing:'XVPTests/CodecTests/optionalAMRWB()' test
) > "$out/run.log" 2>&1 || status=$?
node lab/apple/ios-matrix.mjs --strict --host ios-simulator --target "id=$2" \
    --revision "$(cat "$out/revision")" --catalogue "$out/catalogue.json" --mode "$3" \
    "$out/run.log" > "$out/matrix.json" || status=1
# Xcode can exit successfully with omitted or disabled tests.
for test in 'localConformance(_:) with 42 test cases' 'optionalSpeech()' 'optionalVVC()' 'optionalAPE()' 'optionalAMRNB()' 'optionalAMRWB()'; do
    grep -F "Test $test passed after" "$out/run.log" || status=1
done
grep -F 'Test run with 7 tests in 1 suite passed after' "$out/run.log" || status=1
exit "$status"
