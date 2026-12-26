#!/bin/sh
set -eu
src=$1
build=$2
output=$3
shift 3
# The rest are static archives, further wrapper sources and compiler flags.
archives= wrappers=codecs/worker.c options= system=
for item in "$@"; do
  case "$item" in
    *.a) archives="$archives $item" ;;
    *.c) wrappers="$wrappers $item" ;;
    -l*) system="$system $item" ;;
    *) options="$options $item" ;;
  esac
done
# Only libopenmpt uses exceptions. Its caller loads the whole file first, so no
# function that handles one is ever suspended.
lenient=
case "$options" in *-fwasm-exceptions*) lenient=-Wno-error=emcc ;; esac
# The reader is configured without the picture and sample converters.
libraries=
for name in avformat avcodec swscale swresample avutil; do
  if [ -f "$build/lib$name/lib$name.a" ]; then libraries="$libraries $build/lib$name/lib$name.a"; fi
done
# Asyncify suspends the module only inside the host read. That call is reached
# through the demuxers alone, so the codecs, converters and utility routines
# never need the unwinding instrumentation. Excluding them keeps the decoder
# inner loops at full speed and removes about a quarter of the module. A name
# that libavformat or the worker also defines stays instrumented. No C++ code
# reads the host either, and it goes by its readable names here.
lists=$(mktemp -d)
trap 'rm -rf "$lists"' EXIT
functions() { emnm --defined-only "$@" 2> /dev/null | awk 'NF == 3 && $2 ~ /^[TtWw]$/ { print $3 }' | sort -u; }
functions "$build/libavformat/libavformat.a" > "$lists/io"
for file in $wrappers; do
  # shellcheck disable=SC2086
  emcc -Os -flto -msimd128 -sUSE_ZLIB=1 $options -I"$build" -I"$src" -c "$file" -o "$lists/$(basename "$file" .c).o"
done
functions "$lists/"*.o >> "$lists/io"
sort -u "$lists/io" -o "$lists/io"
plain=
for archive in $libraries $archives; do
  case "$archive" in */libavformat.a) ;; *) plain="$plain $archive" ;; esac
done
# shellcheck disable=SC2086
functions $plain | comm -23 - "$lists/io" | awk '
  BEGIN { printf "[\"*::*\",\"operator*\"" }
  { printf ",\"%s\"", $0 }
  END { print "]" }' > "$lists/remove.json"
# shellcheck disable=SC2086
emcc --no-entry -Os -flto -msimd128 -sUSE_ZLIB=1 -Wall -Werror $lenient -I"$build" -I"$src" \
  $wrappers $libraries $archives $system -sSTRICT -sINCOMING_MODULE_JS_API=locateFile,instantiateWasm -sEXPORT_ES6 -sENVIRONMENT=worker -sFILESYSTEM=0 \
  -sALLOW_MEMORY_GROWTH -sMAXIMUM_MEMORY=256MB -sSTACK_SIZE=1MB \
  -sASYNCIFY -sASYNCIFY_STACK_SIZE=131072 -sASYNCIFY_REMOVE=@"$lists/remove.json" \
  -sEXPORTED_RUNTIME_METHODS=ccall $options \
  -o "$output" 2> "$lists/log" || {
  cat "$lists/log" >&2
  exit 1
}
# Functions removed as unreachable are still listed. Keep every other diagnostic.
grep -v 'Asyncify removelist contained a non-existing function name' "$lists/log" >&2 || true
