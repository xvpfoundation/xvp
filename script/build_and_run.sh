#!/usr/bin/env bash
# Builds the Mac player and opens it, in place of one that runs from this checkout.
set -euo pipefail

cd -P "$(dirname "$0")/.."
source script/rust-env.sh
app="$PWD/target/macos/XVP.app"
binary="$app/Contents/MacOS/XVPMac"
mode="${1:-}"

case "$mode" in
  "" | --verify | --debug | --logs | --telemetry) ;;
  *)
    echo "Usage: $0 [--verify|--debug|--logs|--telemetry]" >&2
    exit 2
    ;;
esac

# A build in a second checkout can have the same executable name.
is_player() {
  [[ "$1" =~ ^[1-9][0-9]*$ ]] && [[ "$(ps -ww -p "$1" -o comm= 2> /dev/null)" == "$binary" ]]
}

player_processes() {
  local pid candidates
  candidates="$(pgrep -x -u "$UID" XVPMac)" || [[ $? == 1 ]] || return 1
  for pid in $candidates; do
    if is_player "$pid"; then
      printf '%s\n' "$pid"
    fi
  done
}

prior_running() {
  local pid
  for pid in $prior; do
    if is_player "$pid"; then return 0; fi
  done
  return 1
}

# Keep the running app available if compilation or packaging fails.
cargo xtask macos-app
prior="$(player_processes)"
for pid in $prior; do
  # A process can exit between enumeration and signalling.
  if is_player "$pid" && ! kill -TERM "$pid" && is_player "$pid"; then
    echo "Could not stop the previous player ($pid)." >&2
    exit 1
  fi
done
attempts=0
while prior_running; do
  if ((attempts >= 50)); then
    echo "The previous player did not exit within five seconds." >&2
    exit 1
  fi
  sleep 0.1
  attempts=$((attempts + 1))
done

if [[ "$mode" == --debug ]]; then
  exec xcrun lldb "$binary"
fi
/usr/bin/open -n "$app"
case "$mode" in
  --verify)
    sleep 2
    current="$(player_processes)"
    for pid in $current; do
      if [[ $'\n'"$prior"$'\n' != *$'\n'"$pid"$'\n'* ]]; then
        printf '%s\n' "$pid"
        exit 0
      fi
    done
    echo "No new process for the built XVP app was found." >&2
    exit 1
    ;;
  --logs) exec /usr/bin/log stream --level info --predicate 'process == "XVPMac"' ;;
  --telemetry) exec /usr/bin/log stream --level info --predicate 'subsystem == "com.xvpfoundation.xvp.macos"' ;;
esac
