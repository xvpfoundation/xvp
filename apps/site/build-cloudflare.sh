#!/usr/bin/env bash
# Workers Builds runs this for every merge into main, after installing the dependencies of apps/site.
# The player is compiled here from the same commit, as for xvp.app. The decoders and the videos are
# downloaded, because these machines have neither Emscripten nor FFmpeg.
set -euo pipefail
cd "$(dirname "$0")/../.."
npm ci --ignore-scripts --no-audit --no-fund
curl -fsS --retry 3 https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none
export PATH="$PWD/node_modules/.bin:$HOME/.cargo/bin:$PATH"
sh script/install-bindgen.sh
bash script/fetch-codecs.sh
npm run pack:web

cd apps/site
node build.mjs --published-media
npx cf build
