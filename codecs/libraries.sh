#!/usr/bin/env bash
# Build the libraries that only the module for rare formats links: libopenmpt
# for tracker music, libgme for game music, codec2 for speech and uavs3d for
# AVS3 video. Each becomes a static archive with a pkg-config file, so FFmpeg
# finds them through its ordinary configure options. The sources are unmodified.
set -euo pipefail
tools=$1
prefix=$2
jobs=${3:-4}
flags=(-Os -flto -msimd128 -DNDEBUG -w)

# compile <library> <compiler> <flags> -- <files>
compile() {
  local library=$1 compiler=$2 args=() file
  shift 2
  while [[ "$1" != -- ]]; do
    args+=("$1")
    shift
  done
  shift
  mkdir -p "$prefix/obj/$library"
  local pids=() status=0
  for file in "$@"; do
    # Name each object after its path, since folders repeat file names.
    "$compiler" "${flags[@]}" ${args[@]+"${args[@]}"} -c "$file" \
      -o "$prefix/obj/$library/$(tr '/ ' '__' <<< "${file#"$tools"/}").o" &
    pids+=($!)
    if ((${#pids[@]} >= jobs)); then
      wait "${pids[0]}" || status=1
      pids=("${pids[@]:1}")
    fi
  done
  for file in ${pids[@]+"${pids[@]}"}; do wait "$file" || status=1; done
  return "$status"
}

# archive <library> <version> <include folder>
archive() {
  emar rcs "$prefix/lib/lib$1.a" "$prefix/obj/$1/"*.o
  printf 'Name: %s\nDescription: %s\nVersion: %s\nLibs: -L%s -l%s\nCflags: -I%s\n' \
    "$1" "$1" "$2" "$prefix/lib" "$1" "$prefix/include/$3" > "$prefix/lib/pkgconfig/lib$1.pc"
}

rm -rf "$prefix"
mkdir -p "$prefix/lib/pkgconfig" "$prefix/generated"

# libopenmpt reports damaged files with C++ exceptions, caught in its C API.
mpt="$tools/libopenmpt-0.8.11"
mkdir -p "$prefix/include/libopenmpt"
cp "$mpt/libopenmpt/"libopenmpt{,_config,_version}.h "$mpt/libopenmpt/"libopenmpt_stream_callbacks_*.h \
  "$prefix/include/libopenmpt/"
compile openmpt em++ -std=c++20 -fwasm-exceptions -DLIBOPENMPT_BUILD -DMPT_BUILD_DEFAULT_DEPENDENCIES=0 \
  -I"$mpt" -I"$mpt/src" -I"$mpt/common" -- \
  "$mpt"/common/*.cpp "$mpt"/soundlib/*.cpp "$mpt"/soundlib/plugins/*.cpp \
  "$mpt"/soundlib/plugins/dmo/*.cpp "$mpt"/sounddsp/*.cpp \
  "$mpt"/libopenmpt/libopenmpt_{c,cxx,impl,ext_impl}.cpp
archive openmpt 0.8.11 .

# Of the three YM2612 emulators in libgme, one is under the GPL. Use Nuked,
# which is under the LGPL like the rest of the library.
gme="$tools/libgme-0.6.6/gme"
mkdir -p "$prefix/include/gme"
cp "$gme/gme.h" "$prefix/include/gme/"
units=()
for file in "$gme"/*.cpp; do
  case "$file" in *Ym2612_MAME.cpp | *Ym2612_GENS.cpp) ;; *) units+=("$file") ;; esac
done
options=(-DVGM_YM2612_NUKED -DHAVE_ZLIB_H -sUSE_ZLIB=1 -DBLARGG_LITTLE_ENDIAN=1)
compile gme em++ -std=c++11 -fno-exceptions -fno-rtti "${options[@]}" -- "${units[@]}"
compile gme emcc "${options[@]}" -- "$gme/ext/emu2413.c"
archive gme 0.6.6 .

# Compile only the speech codec, not the modems. The library generates its
# tables with a small program that runs on the build machine.
speech="$tools/codec2-1.2.0/src"
generated="$prefix/generated"
mkdir -p "$prefix/include/codec2" "$generated/codec2"
cc -O1 -w "$speech/generate_codebook.c" -o "$generated/generate" -lm
printf '%s\n' '#define CODEC2_VERSION_MAJOR 1' '#define CODEC2_VERSION_MINOR 2' \
  '#define CODEC2_VERSION_PATCH 0' '#define CODEC2_VERSION "1.2.0"' > "$generated/codec2/version.h"
cp "$speech/codec2.h" "$generated/codec2/version.h" "$prefix/include/codec2/"
(
  cd "$speech/codebook"
  table() { "$generated/generate" "${@:2}" > "$generated/$1.c"; }
  table codebook lsp_cb lsp{1,2,3,4,5,6,7,8,9,10}.txt
  table codebookd lsp_cbd dlsp{1,2,3,4,5,6,7,8,9,10}.txt
  table codebookjmv lsp_cbjmv lspjmv{1,2,3}.txt
  table codebookge ge_cb gecb.txt
  table codebooknewamp1 newamp1vq_cb train_120_{1,2}.txt
  table codebooknewamp1_energy newamp1_energy_cb newamp1_energy_q.txt
)
units=("$generated"/*.c)
for name in codec2 codec2_fft interp kiss_fft kiss_fftr lpc lsp mbest newamp1 nlp pack phase postfilter quantise sine; do
  units+=("$speech/$name.c")
done
compile codec2 emcc -I"$speech" -I"$generated" -- "${units[@]}"
archive codec2 1.2.0 .

# The portable C paths of uavs3d, which decodes with one thread here. Its build
# writes a version header above the sources, so compile a copy. The library
# prints that version whenever a decoder opens. Keep it out of the console.
avs="$generated/uavs3d/source"
mkdir -p "$generated/uavs3d"
cp -R "$tools/uavs3d-1.2/source" "$avs"
printf '%s\n' '#define VER_MAJOR 1' '#define VER_MINOR 2' '#define VER_BUILD 0' \
  '#define VERSION_TYPE "release"' '#define VERSION_STR "1.2.0"' '#define VERSION_SHA1 ""' \
  > "$generated/uavs3d/version.h"
printf '%s\n' '#include <stdio.h>' '#define printf(...) ((void)0)' > "$generated/quiet.h"
cp "$avs/decoder/uavs3d.h" "$prefix/include/"
compile uavs3d emcc -include "$generated/quiet.h" -DCOMPILE_10BIT=1 -DBIT_DEPTH=10 \
  -I"$avs/decore" -I"$avs/decoder" -- \
  "$avs"/decore/{alf,com_table,com_util,deblock,inter_pred,intra_pred,inv_trans,pic_manager,recon,sao,threadpool}.c \
  "$avs"/decoder/*.c
archive uavs3d 1.2.0 .
mv "$prefix/lib/pkgconfig/libuavs3d.pc" "$prefix/lib/pkgconfig/uavs3d.pc"
