#!/bin/sh
# Start an app that has the published SDK, shrunk by R8, and see that a clip plays to its end.
# `cargo xtask android-check` builds that app. Run this after it, from the repository root.
set -eu
: "${ANDROID_SERIAL:?Select a dedicated Android test device}"
app=com.example.consumer
adb install -r packages/xvp-android/consumer/build/outputs/apk/release/consumer-release.apk
# A plain time, because Android 8 knows no other. What is older belongs to the last run.
start=$(adb shell date '+%m-%d_%H:%M:%S.000' | tr '_' ' ')
adb shell am force-stop "$app"
adb shell am start -W -n "$app/.MainActivity"
end=
for _ in $(seq 30); do
    end=$(adb logcat -d -t "$start" -s Consumer:I | grep 'Finished(' || true)
    [ -z "$end" ] || break
    sleep 1
done
adb uninstall "$app"
echo "$end"
case $end in
*reason=Ended*error=null*) ;;
*)
    echo "The clip did not play to its end. adb logcat -s Consumer XVP AndroidRuntime says why." >&2
    exit 1
    ;;
esac
