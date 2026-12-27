#!/bin/sh
# Host builds of shared playback policy and Rust browser adapter logic.
# No change to rust-toolchain.toml or the shipping wasm32 artifacts.
set -eu
cd "$(dirname "$0")/.."
. script/rust-env.sh
toolchain=${XVP_ASAN_TOOLCHAIN:-nightly-2026-12-20}
version=$(rustc "+$toolchain" -vV)
printf "%s\n" "$version"
host=$(printf "%s\n" "$version" | sed -n 's/^host: //p')
case "$host" in
  aarch64-apple-darwin | x86_64-apple-darwin | aarch64-unknown-linux-gnu | x86_64-unknown-linux-gnu) ;;
  *)
    echo "Unsupported AddressSanitizer host $host" >&2
    exit 1
    ;;
esac
export CARGO_TARGET_DIR="${XVP_ASAN_TARGET:-target/web-asan}"
export RUSTFLAGS="-Zsanitizer=address"
unset CARGO_ENCODED_RUSTFLAGS
cargo "+$toolchain" test --locked -Zbuild-std --target "$host" -p xvp-core -p xvp-web -p xvp-web-files
