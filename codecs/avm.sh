#!/usr/bin/env bash
# Build the AV2 reference decoder: avm.sh <source> <output> <jobs>
# The library has SIMD versions of its inner loops for x86. Those written with
# compiler intrinsics also compile to WebAssembly SIMD. Its own build cannot do
# that, since a few old helpers are x86 assembly. So configure it without SIMD,
# then point its dispatch headers at the intrinsics and add them here.
set -euo pipefail
src=$1
out=$2
jobs=$3
# Its build writes the headers again whenever it runs. The compiler looks for
# them here first.
flags="-O3 -msimd128 -sSUPPORT_LONGJMP=wasm -iquote$out/simd"
# Leave out the encoder, tools, threads and network models. The size limit
# matches the largest picture the player accepts.
emcmake cmake -S "$src" -B "$out" -G Ninja -DCMAKE_BUILD_TYPE=Release -DAVM_TARGET_CPU=generic \
  -DENABLE_TESTS=0 -DENABLE_TOOLS=0 -DENABLE_DOCS=0 -DENABLE_EXAMPLES=0 -DENABLE_WERROR=0 \
  -DCONFIG_TENSORFLOW_LITE=0 -DCONFIG_ML_PART_SPLIT=0 -DCONFIG_DIP_EXT_PRUNING=0 \
  -DCONFIG_LIBYUV=0 -DCONFIG_WEBM_IO=0 -DCONFIG_AV2_ENCODER=0 -DCONFIG_MULTITHREAD=0 \
  -DCONFIG_RUNTIME_CPU_DETECT=0 -DCONFIG_SIZE_LIMIT=1 -DDECODE_WIDTH_LIMIT=4096 \
  -DDECODE_HEIGHT_LIMIT=4096 -DCMAKE_C_FLAGS="$flags" -DCMAKE_CXX_FLAGS="$flags"
config="$out/simd/config"
mkdir -p "$config"
sed -E 's/^(#define HAVE_(SSE|SSE2|SSE3|SSSE3|SSE4_1|AVX|AVX2)) 0$/\1 1/' \
  "$out/config/avm_config.h" > "$config/avm_config.h"

# Every variant is declared, and the best one chosen at compile time.
dispatch() {
  perl "$src/cmake/rtcd.pl" --arch=x86_64 --sym="$1" --config="$config/avm_config.h" \
    --disable-mmx --disable-sse4_2 "$src/$2" > "$config/$1.h"
}
dispatch avm_dsp_rtcd avm_dsp/avm_dsp_rtcd_defs.pl
dispatch avm_scale_rtcd avm_scale/avm_scale_rtcd.pl
dispatch av2_rtcd av2/common/av2_rtcd_defs.pl

# The intrinsics for common and decoding code, as the library's build lists them.
units=()
while read -r file; do units+=("$src/$file"); done < <(
  cat "$src/avm_dsp/avm_dsp.cmake" "$src/av2/av2.cmake" | awk '
    /(COMMON|DECODER)_INTRIN_(SSE2|SSSE3|SSE4_1|AVX2)/ { on = 1 }
    on { while (match($0, /\$\{AVM_ROOT\}\/[^"]*_(sse2|ssse3|sse4|avx2)\.c/)) {
           print substr($0, RSTART + 12, RLENGTH - 12); $0 = substr($0, RSTART + RLENGTH) } }
    /\)/ { on = 0 }' | sort -u
)
compile() {
  emcc $flags -DNDEBUG -std=c11 -mavx2 -msse4.1 -w -I"$src" -I"$out" -c "$1" -o "$out/simd/$(basename "$1" .c).o"
}
export -f compile
export flags src out
printf '%s\0' "${units[@]}" | xargs -0 -P "$jobs" -I{} bash -c 'compile "$1"' _ {}

# What only exists in assembly falls back to portable C.
emnm --defined-only "$out/simd/"*.o 2> /dev/null | awk '$2 == "T" { print $3 }' | sort -u > "$out/simd/defined"
for header in "$config"/{avm_dsp,avm_scale,av2}_rtcd.h; do
  # The startup check reads the processor's features, which means nothing here.
  sed -E '/^#include "avm_ports\/x86.h"/d; /^static void setup_rtcd_internal/,/^}/{ /^[{}]|^static/!d; }' "$header" | awk '
    NR == FNR { have[$1] = 1; next }
    /^#define [a-z0-9_]+ [a-z0-9_]+_(sse|sse2|sse3|ssse3|sse4_1|avx|avx2)$/ && !($3 in have) { $3 = $2 "_c" }
    { print }' "$out/simd/defined" - > "$header.new"
  mv "$header.new" "$header"
done
ninja -C "$out" -j "$jobs" avm
emar q "$out/libavm.a" "$out/simd/"*.o
