#!/usr/bin/env bash
# Workers Builds runs this for every merge into main. Its machines have Node.js, but neither
# Rust nor Emscripten. So the engine is compiled here, and the decoders are downloaded.
set -euo pipefail
cd "$(dirname "$0")/../.."
npm ci --ignore-scripts --no-audit --no-fund

curl -fsS --retry 3 https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none
export PATH="$HOME/.cargo/bin:$PATH"
version=$(sed -n '/^name = "wasm-bindgen"$/{n;s/version = "\(.*\)"/\1/p;}' Cargo.lock)
name="wasm-bindgen-$version-x86_64-unknown-linux-musl"
curl -fsSL --retry 3 \
  "https://github.com/wasm-bindgen/wasm-bindgen/releases/download/$version/$name.tar.gz" \
  | tar xz --strip-components=1 -C "$HOME/.cargo/bin" "$name/wasm-bindgen"

bash script/fetch-codecs.sh
cargo run --locked -p xtask -- prepare-web
npx vite build apps/xvp-app
