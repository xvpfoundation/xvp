#!/usr/bin/env bash
# Take the decoders from the published SDK instead of compiling them, on a machine without
# Emscripten. codecs/published.txt has the digest of the recipe that they were built with,
# and of each file. After a change to the recipe, build the decoders and copy build.txt there.
# If a decoder differs, publish the SDK as well. source.tar.gz is made here, from this checkout.
set -euo pipefail
cd "$(dirname "$0")/.."
list="$PWD/codecs/published.txt"
out=packages/xvp-web/public/codecs

# The recipe is the list of files that the build script reads.
eval "$(grep '^sources=(' script/build-codecs.sh)"
recipe=$(shasum -a 256 "${sources[@]}" | shasum -a 256 | cut -d' ' -f1)
if [[ "$recipe" != "$(head -1 "$list")" ]]; then
  echo 'The decoders changed since they were published. See script/fetch-codecs.sh.' >&2
  exit 1
fi

mkdir -p "$out"
cd "$out"
published() { tail -n +2 "$list" | grep -v '  source.tar.gz$'; }
published | cut -c67- | while read -r name; do
  case $name in
    *.wasm | *.mjs) echo "assets/$name" ;;
    *) echo "codecs/$name" ;;
  esac
done | xargs -P 6 -I{} sh -c 'curl -fsS --retry 3 -m 120 "https://xvpfoundation.com/sdk/$1" -o "${1#*/}"' _ {}
published | shasum -a 256 --check --quiet

# Another zlib may compress the same sources to other bytes, so build.txt gets the digest of these.
(cd "$OLDPWD" && python3 codecs/bundle.py "$out/source.tar.gz" "${sources[@]}")
bundle=$(shasum -a 256 source.tar.gz)
sed "s/^.*  source\.tar\.gz$/$bundle/" "$list" > build.txt
