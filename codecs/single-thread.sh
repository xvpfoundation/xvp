#!/usr/bin/env bash
# Meson enables a shared-memory worker pool for every threads dependency.
# dav1d uses one thread here. Emscripten supplies the single-thread pthread API.
set -e
args=()
for arg in "$@"; do
  case "$arg" in
    -pthread | -sPTHREAD_POOL_SIZE=*) ;;
    *) args+=("$arg") ;;
  esac
done
exec emcc "${args[@]}"
