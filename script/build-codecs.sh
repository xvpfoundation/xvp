#!/usr/bin/env bash
# Run from the repository root. Keep the toolchain and source outside the site.
set -eo pipefail
version=9.0.3
dav=dav1d-1.5.4
dav_digest=686616b7c69eb88d44459391ab25cac13b6647a3b288835c5784e71c1514a5c5
sdk=7.0.5
revision=5ae2b4675db7bf3f066f9b2c74f6e45837e2c0dd
digest=ca9648b3add91f598ae8fecdddc18d8e58adc210efff22fd14a3ed39664aa7da
root="$PWD"
tools="$root/.tools"
src="$tools/ffmpeg-$version"
out="$root/packages/xvp-web/public/codecs"
hash() { shasum -a 256 | cut -d' ' -f1; }
sources=(LICENSE codecs/av2.c codecs/avm.sh codecs/bundle.py codecs/dovi.c codecs/ivf.c codecs/wasm.ini codecs/single-thread.sh codecs/configure.sh codecs/libraries.sh codecs/link.sh codecs/midi.c codecs/worker.c codecs/README.md script/build-codecs.sh)
recipe=$(shasum -a 256 "${sources[@]}" | hash)
# Recompute the fixed list. Never interpret filenames from a cached manifest.
manifest() {
  echo "$recipe"
  (cd "$1" && shasum -a 256 reader.wasm reader.mjs ffmpeg.wasm ffmpeg.mjs \
    extra.wasm extra.mjs av2.wasm av2.mjs source.tar.gz license.txt "ffmpeg-$version.tar.xz" "$dav.tar.xz" dav1d.txt \
    libgme-0.6.6.tar.gz codec2-1.2.0.tar.gz extra.txt av2.txt)
}
if [[ -f "$out/build.txt" ]] && cached=$(manifest "$out" 2> /dev/null) \
  && [[ "$cached" == "$(cat "$out/build.txt")" ]]; then exit 0; fi
mkdir -p "$tools" "$out"

if [[ ! -f "$src.tar.xz" ]]; then
  curl -fL --retry 3 "https://ffmpeg.org/releases/ffmpeg-$version.tar.xz" -o "$src.tar.xz.tmp"
  mv "$src.tar.xz.tmp" "$src.tar.xz"
fi
echo "$digest  $src.tar.xz" | shasum -a 256 -c -
if [[ ! -f "$src/configure" ]]; then tar -xf "$src.tar.xz" -C "$tools"; fi

if ! command -v emcc > /dev/null; then
  if [[ ! -x "$tools/emsdk/emsdk" ]]; then
    git clone --quiet --depth 1 --branch "$sdk" https://github.com/emscripten-core/emsdk.git "$tools/emsdk"
  fi
  if [[ ! -f "$tools/emsdk/.emscripten" ]]; then
    if [[ $(git -C "$tools/emsdk" rev-parse HEAD) != "$revision" ]]; then
      echo 'Unexpected emsdk revision. Supply the pinned emcc on PATH.' >&2
      exit 1
    fi
    "$tools/emsdk/emsdk" install "$sdk"
    "$tools/emsdk/emsdk" activate "$sdk"
  fi
  source "$tools/emsdk/emsdk_env.sh" > /dev/null 2>&1
fi
if ! emcc --version | grep -F " $sdk " > /dev/null; then
  echo "Use Emscripten $sdk for the codec build." >&2
  exit 1
fi

# Keep the packet reader independent of the AV1 decoder. The software
# module links dav1d statically and runs on a single dedicated worker.
dav_prefix="$tools/web-$dav-$({
  echo "$sdk $dav_digest"
  cat codecs/wasm.ini codecs/single-thread.sh
} | hash)"
build_dav1d() {
  if [[ ! -f "$tools/$dav.tar.xz" ]]; then
    curl -fsSL --retry 3 "https://downloads.videolan.org/pub/videolan/dav1d/1.5.4/$dav.tar.xz" -o "$tools/$dav.tar.xz.tmp"
    mv "$tools/$dav.tar.xz.tmp" "$tools/$dav.tar.xz"
  fi
  echo "$dav_digest  $tools/$dav.tar.xz" | shasum -a 256 -c -
  if [[ ! -f "$tools/$dav/meson.build" ]]; then tar -xf "$tools/$dav.tar.xz" -C "$tools"; fi
  if [[ ! -f "$dav_prefix/lib/libdav1d.a" ]]; then
    meson setup "$dav_prefix/build" "$tools/$dav" --cross-file codecs/wasm.ini \
      --prefix="$dav_prefix" --libdir=lib --buildtype=minsize --default-library=static \
      -Denable_asm=false -Denable_tools=false -Denable_tests=false -Denable_docs=false
    meson compile -C "$dav_prefix/build" -j "${XVP_JOBS:-4}"
    meson install -C "$dav_prefix/build" --no-rebuild
  fi
  # FFmpeg's configure probe must use the same single-thread link flags.
  mkdir -p "$dav_prefix/pkgconfig"
  sed -E 's/ -pthread//g; s/ -sPTHREAD_POOL_SIZE=[0-9]+//g' \
    "$dav_prefix/lib/pkgconfig/dav1d.pc" > "$dav_prefix/pkgconfig/dav1d.pc"
}

# The module for rare formats links four more libraries and two headers that
# play MIDI. Each source is pinned by digest and built without changes.
fetch() {
  local archive="$tools/$1.tar.gz" folder="$tools/$1"
  if [[ ! -f "$archive" ]]; then
    curl -fsSL --retry 3 "$3" -o "$archive.tmp"
    mv "$archive.tmp" "$archive"
  fi
  echo "$2  $archive" | shasum -a 256 -c -
  if [[ ! -d "$folder" ]]; then
    mkdir -p "$folder.tmp"
    tar -xzf "$archive" -C "$folder.tmp" --strip-components 1
    mv "$folder.tmp" "$folder"
  fi
}
extra_sources='libopenmpt-0.8.11 ae4066f3b1d2d1dd7989d6cefd94a01a3b4c4ef486a534e4bdb3a70eaad755ca https://lib.openmpt.org/files/libopenmpt/src/libopenmpt-0.8.11+release.makefile.tar.gz
libgme-0.6.6 e24407e28b0f9cff49fe725c9b5f71c0d6afd85176e907a3413188dc8dc142b7 https://github.com/libgme/game-music-emu/releases/download/0.6.6/libgme-0.6.6-src.tar.gz
codec2-1.2.0 5acededfae3cc2ca92d99d03166acae02c3b4062b125a80d394c6e873a768edb https://codeload.github.com/drowe67/codec2/tar.gz/06d4c11e699b0351765f10398abb4f663a984f36
uavs3d-1.2 1c1eb778b6080bc01493180ea7ae671c6444ce3aa760b5d021ba882eb0f9e3a0 https://codeload.github.com/uavs3/uavs3d/tar.gz/0e20d2c291853f196c68922a264bcd8471d75b68'
synth="$tools/tinysoundfont"
synth_files='tsf.h 70d55963c98f60ebb81518eaa1f25d46888d5180eb5f5289fd6b74ffc177d197
tml.h 93257db259e0efb2ea2037d7157841bec8cb4a2d7986286e43c8090705326546
LICENSE ef10cb839de73fb6d5d32ea7151979e87809a6df70dc7e7ee8457ae1c9e7aa7e'
extra_prefix="$tools/web-extra-$({
  echo "$sdk $extra_sources"
  cat codecs/libraries.sh
} | hash)"
build_libraries() {
  local name digest address
  while read -r name digest address; do fetch "$name" "$digest" "$address"; done <<< "$extra_sources"
  mkdir -p "$synth"
  while read -r name digest; do
    if [[ ! -f "$synth/$name" ]]; then
      curl -fsSL --retry 3 -o "$synth/$name" \
        "https://raw.githubusercontent.com/schellingb/TinySoundFont/a3621a19c6504885cd9583e6e26c35bc954fc8ec/$name"
    fi
    echo "$digest  $synth/$name" | shasum -a 256 -c -
  done <<< "$synth_files"
  if [[ ! -f "$extra_prefix/complete" ]]; then
    bash codecs/libraries.sh "$tools" "$extra_prefix" "${XVP_JOBS:-4}"
    touch "$extra_prefix/complete"
  fi
}

# The AV2 reference decoder.
avm_source='avm-1.0.0 073fc0f92a036a97b0067b6173e6367f1cf349e0fcd9fcb6a641b6d5720591ac https://codeload.github.com/AOMediaCodec/avm/tar.gz/refs/tags/v1.0.0'
avm_prefix="$tools/web-avm-$({
  echo "$sdk $avm_source"
  cat codecs/avm.sh
} | hash)"
build_avm() {
  # shellcheck disable=SC2086
  fetch $avm_source
  if [[ ! -f "$avm_prefix/complete" ]]; then
    bash codecs/avm.sh "$tools/avm-1.0.0" "$avm_prefix" "${XVP_JOBS:-4}"
    touch "$avm_prefix/complete"
  fi
}

build_module() {
  local name=$1 libraries build
  shift
  libraries=$({
    echo "$sdk $digest $*"
    if [[ "$name" == ffmpeg ]]; then echo "$dav_prefix"; fi
    if [[ "$name" == extra ]]; then echo "$extra_prefix"; fi
    cat codecs/configure.sh
  } | hash)
  build="$tools/ffbuild-$libraries"
  if [[ ! -f "$build/recipe" || $(cat "$build/recipe") != "$libraries" ]]; then
    mkdir -p "$build"
    (
      cd "$build"
      sh "$root/codecs/configure.sh" "$src" "$@"
      emmake make -j"${XVP_JOBS:-4}"
      echo "$libraries" > recipe
    )
  fi
  # Configure can silently omit an unavailable component.
  local feature
  local checks=(MOV_DEMUXER MATROSKA_DEMUXER)
  local link=()
  if [[ "$name" == av2 ]]; then
    link+=(codecs/av2.c codecs/ivf.c -DAV2=1 "-I$tools/avm-1.0.0" -Wno-unused-command-line-argument -sINITIAL_MEMORY=32MB -sMAXIMUM_MEMORY=1GB -sSUPPORT_LONGJMP=wasm)
    link+=("$avm_prefix/libavm.a" -lc++ -lc++abi)
  else
    checks+=(FLAC_DEMUXER WAV_DEMUXER IVF_DEMUXER AV1_PARSER OMA_DEMUXER AMR_DEMUXER VC1T_DEMUXER)
  fi
  if [[ "$name" == ffmpeg ]]; then
    checks+=(PGSSUB_DECODER DVDSUB_DECODER DVBSUB_DECODER)
    checks+=(LIBDAV1D_DECODER VVC_DECODER APE_DECODER)
    checks+=(CFHD_DECODER UTVIDEO_DECODER MAGICYUV_DECODER AVRP_DECODER R10K_DECODER SMC_DECODER)
    checks+=(ADPCM_G722_DECODER AMR_PARSER AMRNB_DECODER AMRWB_DECODER GSM_DECODER GSM_MS_DECODER SPEEX_DECODER)
    link+=("$dav_prefix/lib/libdav1d.a" codecs/dovi.c -DDOLBY=1)
  fi
  if [[ "$name" == extra ]]; then
    checks+=(H264_DECODER HEVC_DECODER INDEO5_DECODER DIRAC_DECODER JPEG2000_DECODER APNG_DECODER ZMBV_DECODER)
    checks+=(TAK_DECODER MPC8_DECODER SHORTEN_DECODER DSD_LSBF_DECODER XSUB_DECODER)
    checks+=(LIBUAVS3D_DECODER LIBCODEC2_DECODER LIBOPENMPT_DEMUXER LIBGME_DEMUXER)
    checks+=(MPC8_DEMUXER SMACKER_DEMUXER BINK_DEMUXER NSV_DEMUXER VOC_DEMUXER DSF_DEMUXER MICRODVD_DEMUXER)
    grep -qx "#define CONFIG_EXTRACT_EXTRADATA_BSF 1" "$build/config_components.h"
    link+=(codecs/midi.c "-I$synth" -fwasm-exceptions -sSUPPORT_LONGJMP=wasm -lc++ -lc++abi)
    link+=("$extra_prefix/lib/"lib{openmpt,gme,codec2,uavs3d}.a)
  fi
  for feature in "${checks[@]}"; do
    grep -qx "#define CONFIG_${feature} 1" "$build/config_components.h" || {
      echo "Missing $feature in $name" >&2
      exit 1
    }
  done
  if [[ "$name" == reader ]]; then link+=(codecs/ivf.c); fi
  sh codecs/link.sh "$src" "$build" "$staging/$name.mjs" "${link[@]}"
}

# Native playback only needs container and packet parsing. Keep all software
# decoders out of the reader module so the browser can load them on demand.
# Keep partially linked modules away from the running demo.
staging=$(mktemp -d "$tools/web-link.XXXXXX")
trap 'rm -rf "$staging"' EXIT
formats=(--enable-demuxer=flac,wav,aiff,tta,wv,w64,caf,au,ape,ivf,oma,amr,vc1t --enable-parser=av1,vvc)
# The reader never converts pictures or samples. Leave both libraries out and
# prefer compact tables, since no decoder inner loop runs in this module.
build_module reader "${formats[@]}" --disable-decoders --disable-swscale --disable-swresample --enable-small
build_dav1d
export PKG_CONFIG_LIBDIR="$dav_prefix/pkgconfig"
export PKG_CONFIG_PATH=
build_module ffmpeg "${formats[@]}" --enable-muxer=mp4 --enable-bsf=aac_adtstoasc \
  --enable-decoder=pgssub,dvdsub,dvbsub \
  --enable-decoder=cfhd,utvideo,magicyuv,avrp,r10k,smc \
  --enable-parser=amr --enable-decoder=adpcm_g722,amrnb,amrwb,gsm,gsm_ms,speex \
  --enable-libdav1d --enable-decoder=libdav1d,vvc,ape --pkg-config=pkg-config
# Every other reader and decoder that FFmpeg offers under the LGPL. The page
# loads this module only for a file or track that neither module above can
# open, so common media never downloads it. Leave out inputs that name other
# files, still picture sequences and integer copies of the float decoders.
# AV1 and VVC never occur in these containers.
build_libraries
export PKG_CONFIG_LIBDIR="$extra_prefix/lib/pkgconfig"
build_module extra --enable-decoders --enable-demuxers --enable-parsers \
  --disable-decoder=av1,vvc,aac_fixed,ac3_fixed,mp1,mp2,mp3,mp3adu,mp3on4 \
  --disable-decoder=anull,vnull,wrapped_avframe,ffwavesynth \
  --disable-demuxer=hls,concat,image2,image2_alias_pix,image2_brender_pix,webm_dash_manifest,ffmetadata,data \
  --enable-bsf=extract_extradata --enable-libopenmpt --enable-libgme --enable-libcodec2 --enable-libuavs3d \
  --extra-cflags="-I$extra_prefix/include" --extra-ldflags="-L$extra_prefix/lib -fwasm-exceptions -sDEFAULT_TO_CXX=1" \
  --pkg-config=pkg-config
# AV2 video in MP4, Matroska or IVF. FFmpeg supplies the first two readers.
build_avm
build_module av2 --disable-demuxers --disable-parsers --disable-decoders --enable-demuxer=mov,matroska
# Everything the licenses of those libraries ask to accompany the module.
{
  notice() { printf '\n%s\n%s\n\n' "$1" "$(printf '=%.0s' {1..72})" && cat "$2"; }
  echo 'The module for rare formats, extra.wasm, statically links these libraries.'
  notice 'libopenmpt 0.8.11 (https://lib.openmpt.org/)' "$tools/libopenmpt-0.8.11/LICENSE"
  notice 'uavs3d 1.2 (https://github.com/uavs3/uavs3d)' "$tools/uavs3d-1.2/COPYING"
  notice 'TinySoundFont (https://github.com/schellingb/TinySoundFont)' "$synth/LICENSE"
  notice 'emu2413, in libgme (https://github.com/digital-sound-antiques/emu2413)' "$tools/libgme-0.6.6/gme/ext/LICENSE"
  notice 'libgme 0.6.6 (https://github.com/libgme/game-music-emu)' "$tools/libgme-0.6.6/license.txt"
  notice 'codec2 1.2.0 (https://github.com/drowe67/codec2)' "$tools/codec2-1.2.0/COPYING"
} > "$staging/extra.txt"
{
  echo 'The module for AV2, av2.wasm, statically links the AV2 reference decoder,'
  echo 'avm 1.0.0 (https://github.com/AOMediaCodec/avm).'
  echo
  cat "$tools/avm-1.0.0/LICENSE"
  printf '\n%s\n\n' "$(printf '=%.0s' {1..72})"
  cat "$tools/avm-1.0.0/PATENTS"
} > "$staging/av2.txt"
cp "$tools/libgme-0.6.6.tar.gz" "$tools/codec2-1.2.0.tar.gz" "$staging/"
cp "$tools/$dav/COPYING" "$staging/dav1d.txt"
cp "$tools/$dav.tar.xz" "$staging/$dav.tar.xz"
cp "$src/COPYING.LGPLv2.1" "$staging/license.txt"
cp "$src.tar.xz" "$staging/ffmpeg-$version.tar.xz"
python3 codecs/bundle.py "$staging/source.tar.gz" "${sources[@]}"
manifest "$staging" > "$staging/build.txt"
mv "$staging/"*.wasm "$staging/"*.mjs "$staging/"*.tar.*z "$staging/"{license,dav1d,extra,av2}.txt "$out/"
mv "$staging/build.txt" "$out/"
